//! N-API promises, async work worker pool, and event-loop completion polling.

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use mozjs::gc::RootedTraceableBox;
use mozjs::jsapi::{self, Heap};
use mozjs::jsval::{ObjectValue, UndefinedValue};
use mozjs::rooted;
use mozjs::rust::wrappers2::JS_IsExceptionPending;
use mozjs::rust::HandleObject;

use super::functions::napi_call_function;
use super::refs_scopes::{napi_delete_reference, napi_get_reference_value};
use super::tsfn::{active_tsfns, NapiThreadsafeFunctionImpl};
use super::values::napi_get_undefined;
use super::{
    check_args, napi_async_complete_callback, napi_async_execute_callback, napi_async_work,
    napi_cancelled, napi_deferred, napi_env, napi_generic_failure, napi_ok, napi_status,
    napi_value, unwrap_val, NapiDeferredImpl, SendPtr,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AsyncWorkPhase {
    Idle,
    Queued,
    Running,
    Cancelled,
    Completed,
}

pub(super) struct NapiAsyncWorkInner {
    pub(super) phase: AsyncWorkPhase,
    pub(super) deleted: bool,
    pub(super) completion_status: napi_status,
}

pub struct NapiAsyncWorkState {
    pub(super) env: napi_env,
    pub(super) cx_id: usize,
    pub(super) runtime_id: crate::runtime_state::RuntimeId,
    pub(super) execute: napi_async_execute_callback,
    pub(super) complete: napi_async_complete_callback,
    pub(super) data: *mut c_void,
    pub(super) inner: Mutex<NapiAsyncWorkInner>,
}

// SAFETY: Worker threads only pass `env` and `data` opaquely to the user's `execute` callback
// per the N-API contract; JS completion runs exclusively on the owning JS thread.
unsafe impl Send for NapiAsyncWorkState {}
// SAFETY: Shared via `Arc` between the owning JS thread and the N-API worker pool with `inner` Mutex synchronization.
unsafe impl Sync for NapiAsyncWorkState {}

pub struct NapiAsyncWorkImpl {
    pub(super) state: Arc<NapiAsyncWorkState>,
}

#[derive(Default)]
pub(super) struct AsyncWorkRegistry {
    pub(super) in_flight_by_cx: HashMap<usize, usize>,
    pub(super) completed: VecDeque<(Arc<NapiAsyncWorkState>, usize)>,
}

pub(super) struct NapiAsyncPool {
    pub(super) queue: Mutex<VecDeque<Arc<NapiAsyncWorkState>>>,
    pub(super) condvar: Condvar,
}

static NAPI_ASYNC_REGISTRY: OnceLock<Mutex<AsyncWorkRegistry>> = OnceLock::new();
static NAPI_ASYNC_POOL: OnceLock<NapiAsyncPool> = OnceLock::new();

pub(super) fn async_registry() -> &'static Mutex<AsyncWorkRegistry> {
    NAPI_ASYNC_REGISTRY.get_or_init(|| Mutex::new(AsyncWorkRegistry::default()))
}

pub(super) fn async_pool_worker_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 8)
}

fn async_pool() -> &'static NapiAsyncPool {
    NAPI_ASYNC_POOL.get_or_init(|| {
        let worker_count = async_pool_worker_count();
        let pool = NapiAsyncPool {
            queue: Mutex::new(VecDeque::new()),
            condvar: Condvar::new(),
        };
        for idx in 0..worker_count {
            let _ = std::thread::Builder::new()
                .name(format!("kod-napi-async-{idx}"))
                .spawn(|| loop {
                    let pool = async_pool();
                    let work = {
                        let mut q = pool.queue.lock().unwrap();
                        loop {
                            if let Some(item) = q.pop_front() {
                                break item;
                            }
                            q = pool.condvar.wait(q).unwrap();
                        }
                    };
                    let should_run = {
                        let mut inner = work.inner.lock().unwrap();
                        if inner.deleted && inner.phase == AsyncWorkPhase::Queued {
                            inner.phase = AsyncWorkPhase::Completed;
                            drop(inner);
                            let mut reg = async_registry().lock().unwrap();
                            if let Some(in_flight) = reg.in_flight_by_cx.get_mut(&work.cx_id) {
                                *in_flight = in_flight.saturating_sub(1);
                                if *in_flight == 0 {
                                    reg.in_flight_by_cx.remove(&work.cx_id);
                                }
                            }
                            false
                        } else if inner.phase == AsyncWorkPhase::Queued {
                            inner.phase = AsyncWorkPhase::Running;
                            true
                        } else {
                            false
                        }
                    };
                    if !should_run {
                        continue;
                    }
                    if let Some(exec_fn) = work.execute {
                        // SAFETY: `work.env` and `work.data` were validated on queue; C addons may
                        // use `data` on the worker thread and must not touch JS state through `env`.
                        unsafe { exec_fn(work.env, work.data) };
                    }
                    let deleted = {
                        let mut inner = work.inner.lock().unwrap();
                        inner.phase = AsyncWorkPhase::Completed;
                        inner.completion_status = napi_ok;
                        inner.deleted
                    };
                    let runtime_id = work.runtime_id;
                    let mut notify_ready = false;
                    {
                        let mut reg = async_registry().lock().unwrap();
                        if deleted {
                            if let Some(in_flight) = reg.in_flight_by_cx.get_mut(&work.cx_id) {
                                *in_flight = in_flight.saturating_sub(1);
                                if *in_flight == 0 {
                                    reg.in_flight_by_cx.remove(&work.cx_id);
                                }
                            }
                        } else {
                            let cx_id = work.cx_id;
                            reg.completed.push_back((work, cx_id));
                            notify_ready = true;
                        }
                    }
                    if notify_ready {
                        crate::runtime_state::notify_runtime(runtime_id);
                    }
                });
        }
        pool
    })
}

pub fn has_async_work_for_cx(raw_cx: *mut jsapi::JSContext) -> bool {
    let cx_id = raw_cx as usize;
    if async_registry()
        .lock()
        .unwrap()
        .in_flight_by_cx
        .get(&cx_id)
        .copied()
        .unwrap_or(0)
        > 0
    {
        return true;
    }

    let tsfn_snapshot: Vec<Arc<NapiThreadsafeFunctionImpl>> = active_tsfns()
        .lock()
        .unwrap()
        .iter()
        .filter(|tsfn| tsfn.cx_id == cx_id)
        .cloned()
        .collect();
    tsfn_snapshot.into_iter().any(|tsfn| {
        if tsfn.is_refed.load(Ordering::SeqCst) {
            return true;
        }
        let guard = tsfn.state.lock().unwrap();
        !guard.queue.is_empty() || (guard.thread_count == 0 && !guard.finalized)
    })
}

/// # Safety
/// Caller must pass a valid SpiderMonkey context and JS object pointers on the active JS thread.
pub unsafe fn poll_async_work(raw_cx: *mut jsapi::JSContext) -> usize {
    let cx_id = raw_cx as usize;
    let items: Vec<Arc<NapiAsyncWorkState>> = {
        let mut reg = async_registry().lock().unwrap();
        let mut mine = Vec::new();
        let mut remaining = VecDeque::with_capacity(reg.completed.len());
        while let Some((work, item_cx_id)) = reg.completed.pop_front() {
            if item_cx_id == cx_id {
                mine.push(work);
            } else {
                remaining.push_back((work, item_cx_id));
            }
        }
        reg.completed = remaining;
        if !mine.is_empty() {
            if let Some(in_flight) = reg.in_flight_by_cx.get_mut(&cx_id) {
                *in_flight = in_flight.saturating_sub(mine.len());
                if *in_flight == 0 {
                    reg.in_flight_by_cx.remove(&cx_id);
                }
            }
        }
        mine
    };
    let mut count = 0usize;
    let mut item_iter = items.into_iter();
    while let Some(work) = item_iter.next() {
        let (deleted, status) = {
            let inner = work.inner.lock().unwrap();
            (inner.deleted, inner.completion_status)
        };
        if deleted {
            continue;
        }
        let env = work.env;
        let complete = work.complete;
        let data = work.data;
        if !env.is_null() {
            let scope = (*env).push_scope(false);
            if let Some(cb) = complete {
                cb(env, status, data);
            }
            let cx = (*env).js_cx();
            let pending = JS_IsExceptionPending(&cx);
            let _ = (*env).pop_scope(scope);
            count += 1;
            if pending {
                let remaining: Vec<Arc<NapiAsyncWorkState>> = item_iter.collect();
                if !remaining.is_empty() {
                    let mut reg = async_registry().lock().unwrap();
                    *reg.in_flight_by_cx.entry(cx_id).or_insert(0) += remaining.len();
                    for rem in remaining.into_iter().rev() {
                        reg.completed.push_front((rem, cx_id));
                    }
                }
                return count;
            }
        }
    }

    let tsfn_snapshot: Vec<Arc<NapiThreadsafeFunctionImpl>> = active_tsfns()
        .lock()
        .unwrap()
        .iter()
        .filter(|tsfn| tsfn.cx_id == cx_id)
        .cloned()
        .collect();
    for tsfn in tsfn_snapshot {
        let (calls, do_finalize) = {
            let mut guard = tsfn.state.lock().unwrap();
            let drained: Vec<SendPtr<c_void>> = guard.queue.drain(..).collect();
            if !drained.is_empty() {
                tsfn.condvar.notify_all();
            }
            let fin = if guard.thread_count == 0 && guard.queue.is_empty() && !guard.finalized {
                guard.finalized = true;
                true
            } else {
                false
            };
            (drained, fin)
        };

        let env = tsfn.env;
        if !calls.is_empty() && !env.is_null() {
            let mut call_iter = calls.into_iter();
            while let Some(call_data) = call_iter.next() {
                let scope = (*env).push_scope(false);
                let mut js_cb: napi_value = ptr::null_mut();
                if !tsfn.func_ref.is_null() {
                    let _ = napi_get_reference_value(env, tsfn.func_ref, &mut js_cb);
                } else {
                    let _ = napi_get_undefined(env, &mut js_cb);
                }
                if let Some(cb) = tsfn.call_js_cb {
                    cb(env, js_cb, tsfn.context, call_data.0);
                } else if !tsfn.func_ref.is_null() && !js_cb.is_null() {
                    let mut undef: napi_value = ptr::null_mut();
                    let _ = napi_get_undefined(env, &mut undef);
                    let _ = napi_call_function(env, undef, js_cb, 0, ptr::null(), ptr::null_mut());
                }
                let cx = (*env).js_cx();
                let pending = JS_IsExceptionPending(&cx);
                let _ = (*env).pop_scope(scope);
                count += 1;
                if pending {
                    let remaining: Vec<SendPtr<c_void>> = call_iter.collect();
                    if !remaining.is_empty() || do_finalize {
                        let mut guard = tsfn.state.lock().unwrap();
                        for rem in remaining.into_iter().rev() {
                            guard.queue.push_front(rem);
                        }
                        if do_finalize {
                            guard.finalized = false;
                        }
                        tsfn.condvar.notify_all();
                    }
                    return count;
                }
            }
        }

        if do_finalize {
            count += 1;
            tsfn.is_refed.store(false, Ordering::SeqCst);
            if !env.is_null() {
                let scope = (*env).push_scope(false);
                if let Some(fin_cb) = tsfn.thread_finalize_cb {
                    fin_cb(env, tsfn.thread_finalize_data, tsfn.context);
                }
                if !tsfn.func_ref.is_null() {
                    let _ = napi_delete_reference(env, tsfn.func_ref);
                }
                let _ = (*env).pop_scope(scope);
            }
            active_tsfns()
                .lock()
                .unwrap()
                .retain(|item| !Arc::ptr_eq(item, &tsfn));
        }
    }

    count
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_promise(
    env: napi_env,
    deferred: *mut napi_deferred,
    promise: *mut napi_value,
) -> napi_status {
    check_args!(env, deferred.is_null(), promise.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let promise_obj = jsapi::NewPromiseObject(env_ref.cx, HandleObject::null().into());
    if promise_obj.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create Promise");
    }
    let d = Box::new(NapiDeferredImpl {
        promise: RootedTraceableBox::from_box(Heap::boxed(promise_obj)),
    });
    *deferred = Box::into_raw(d);
    *promise = env_ref.alloc_value(ObjectValue(promise_obj));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_resolve_deferred(
    env: napi_env,
    deferred: napi_deferred,
    resolution: napi_value,
) -> napi_status {
    check_args!(env, deferred.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let d = Box::from_raw(deferred);
    let res_val = unwrap_val(resolution).unwrap_or_else(UndefinedValue);
    let raw_cx = env_ref.cx;
    rooted!(in(raw_cx) let promise_root = d.promise.get());
    rooted!(in(raw_cx) let res_root = res_val);
    if !jsapi::ResolvePromise(
        raw_cx,
        promise_root.handle().into(),
        res_root.handle().into(),
    ) {
        return env_ref.set_error(napi_generic_failure, "Failed to resolve promise");
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_reject_deferred(
    env: napi_env,
    deferred: napi_deferred,
    rejection: napi_value,
) -> napi_status {
    check_args!(env, deferred.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let d = Box::from_raw(deferred);
    let rej_val = unwrap_val(rejection).unwrap_or_else(UndefinedValue);
    let raw_cx = env_ref.cx;
    rooted!(in(raw_cx) let promise_root = d.promise.get());
    rooted!(in(raw_cx) let rej_root = rej_val);
    if !jsapi::RejectPromise(
        raw_cx,
        promise_root.handle().into(),
        rej_root.handle().into(),
    ) {
        return env_ref.set_error(napi_generic_failure, "Failed to reject promise");
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_async_work(
    env: napi_env,
    _async_resource: napi_value,
    _async_resource_name: napi_value,
    execute: napi_async_execute_callback,
    complete: napi_async_complete_callback,
    data: *mut c_void,
    result: *mut napi_async_work,
) -> napi_status {
    check_args!(env, execute.is_none(), result.is_null());
    let work = Box::new(NapiAsyncWorkImpl {
        state: Arc::new(NapiAsyncWorkState {
            env,
            cx_id: (*env).cx as usize,
            runtime_id: crate::runtime_state::current_runtime_id(),
            execute,
            complete,
            data,
            inner: Mutex::new(NapiAsyncWorkInner {
                phase: AsyncWorkPhase::Idle,
                deleted: false,
                completion_status: napi_ok,
            }),
        }),
    });
    *result = Box::into_raw(work);
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_delete_async_work(
    env: napi_env,
    work: napi_async_work,
) -> napi_status {
    check_args!(env, work.is_null());
    let boxed = Box::from_raw(work);
    {
        let mut inner = boxed.state.inner.lock().unwrap();
        inner.deleted = true;
    }
    drop(boxed);
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_queue_async_work(
    env: napi_env,
    work: napi_async_work,
) -> napi_status {
    check_args!(env, work.is_null());
    let state = Arc::clone(&(*work).state);
    {
        let mut inner = state.inner.lock().unwrap();
        if inner.deleted
            || matches!(
                inner.phase,
                AsyncWorkPhase::Queued | AsyncWorkPhase::Running
            )
        {
            return (*env).set_error(
                napi_generic_failure,
                "Async work is already queued or running",
            );
        }
        inner.phase = AsyncWorkPhase::Queued;
        inner.completion_status = napi_ok;
    }
    {
        let mut reg = async_registry().lock().unwrap();
        *reg.in_flight_by_cx.entry(state.cx_id).or_insert(0) += 1;
    }
    let pool = async_pool();
    {
        let mut q = pool.queue.lock().unwrap();
        q.push_back(state);
    }
    pool.condvar.notify_one();
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_cancel_async_work(
    env: napi_env,
    work: napi_async_work,
) -> napi_status {
    check_args!(env, work.is_null());
    let state = Arc::clone(&(*work).state);
    {
        let mut inner = state.inner.lock().unwrap();
        if inner.deleted || inner.phase != AsyncWorkPhase::Queued {
            return (*env).set_error(
                napi_generic_failure,
                "Async work is not queued and cannot be cancelled",
            );
        }
        inner.phase = AsyncWorkPhase::Cancelled;
        inner.completion_status = napi_cancelled;
    }
    let cx_id = state.cx_id;
    let runtime_id = state.runtime_id;
    async_registry()
        .lock()
        .unwrap()
        .completed
        .push_back((state, cx_id));
    crate::runtime_state::notify_runtime(runtime_id);
    (*env).clear_error()
}
