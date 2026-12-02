//! N-API Threadsafe Functions (`napi_threadsafe_function`).

use std::collections::VecDeque;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use super::refs_scopes::napi_create_reference;
use super::{
    check_args, napi_closing, napi_env, napi_finalize, napi_invalid_arg, napi_ok, napi_queue_full,
    napi_ref, napi_status, napi_threadsafe_function, napi_threadsafe_function_call_js,
    napi_threadsafe_function_call_mode, napi_threadsafe_function_release_mode, napi_tsfn_abort,
    napi_tsfn_nonblocking, napi_value, SendPtr,
};

pub(super) struct TsfnQueueState {
    pub(super) queue: VecDeque<SendPtr<c_void>>,
    pub(super) closing: bool,
    pub(super) thread_count: usize,
    pub(super) finalized: bool,
}

pub struct NapiThreadsafeFunctionImpl {
    pub(super) env: napi_env,
    pub(super) cx_id: usize,
    pub(super) runtime_id: crate::runtime_state::RuntimeId,
    pub(super) func_ref: napi_ref,
    pub(super) max_queue_size: usize,
    pub(super) is_refed: AtomicBool,
    pub(super) state: Mutex<TsfnQueueState>,
    pub(super) condvar: Condvar,
    pub(super) thread_finalize_data: *mut c_void,
    pub(super) thread_finalize_cb: napi_finalize,
    pub(super) context: *mut c_void,
    pub(super) call_js_cb: napi_threadsafe_function_call_js,
}

// SAFETY: `env`, `func_ref`, `thread_finalize_data`, and `context` are only dereferenced on the JS
// thread inside `poll_async_work` / N-API entrypoints; cross-thread signaling uses `state`/`condvar`.
unsafe impl Send for NapiThreadsafeFunctionImpl {}
// SAFETY: Shared across producer threads solely to lock `state`, signal `condvar`, and toggle `is_refed`.
unsafe impl Sync for NapiThreadsafeFunctionImpl {}

static ACTIVE_TSFNS: OnceLock<Mutex<Vec<Arc<NapiThreadsafeFunctionImpl>>>> = OnceLock::new();

pub(super) fn active_tsfns() -> &'static Mutex<Vec<Arc<NapiThreadsafeFunctionImpl>>> {
    ACTIVE_TSFNS.get_or_init(|| Mutex::new(Vec::new()))
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_threadsafe_function(
    env: napi_env,
    func: napi_value,
    _async_resource: napi_value,
    _async_resource_name: napi_value,
    max_queue_size: usize,
    initial_thread_count: usize,
    thread_finalize_data: *mut c_void,
    thread_finalize_cb: napi_finalize,
    context: *mut c_void,
    call_js_cb: napi_threadsafe_function_call_js,
    result: *mut napi_threadsafe_function,
) -> napi_status {
    check_args!(env, result.is_null(), initial_thread_count == 0);
    if func.is_null() && call_js_cb.is_none() {
        return (*env).set_error(
            napi_invalid_arg,
            "Either func or call_js_cb must be provided",
        );
    }

    let mut func_ref: napi_ref = ptr::null_mut();
    if !func.is_null() {
        let status = napi_create_reference(env, func, 1, &mut func_ref);
        if status != napi_ok {
            return status;
        }
    }

    let tsfn = Arc::new(NapiThreadsafeFunctionImpl {
        env,
        cx_id: (*env).cx as usize,
        runtime_id: crate::runtime_state::current_runtime_id(),
        func_ref,
        max_queue_size,
        is_refed: AtomicBool::new(true),
        state: Mutex::new(TsfnQueueState {
            queue: VecDeque::new(),
            closing: false,
            thread_count: initial_thread_count,
            finalized: false,
        }),
        condvar: Condvar::new(),
        thread_finalize_data,
        thread_finalize_cb,
        context,
        call_js_cb,
    });
    active_tsfns().lock().unwrap().push(Arc::clone(&tsfn));
    *result = Arc::into_raw(tsfn) as *mut NapiThreadsafeFunctionImpl;
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_call_threadsafe_function(
    func: napi_threadsafe_function,
    data: *mut c_void,
    is_blocking: napi_threadsafe_function_call_mode,
) -> napi_status {
    if func.is_null() {
        return napi_invalid_arg;
    }
    let tsfn = &*func;
    let mut guard = tsfn.state.lock().unwrap();
    loop {
        if guard.closing || guard.thread_count == 0 {
            return napi_closing;
        }
        if tsfn.max_queue_size == 0 || guard.queue.len() < tsfn.max_queue_size {
            guard.queue.push_back(SendPtr(data));
            drop(guard);
            crate::runtime_state::notify_runtime(tsfn.runtime_id);
            return napi_ok;
        }
        if is_blocking == napi_tsfn_nonblocking {
            return napi_queue_full;
        }
        guard = tsfn.condvar.wait(guard).unwrap();
    }
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_acquire_threadsafe_function(
    func: napi_threadsafe_function,
) -> napi_status {
    if func.is_null() {
        return napi_invalid_arg;
    }
    let tsfn = &*func;
    let mut guard = tsfn.state.lock().unwrap();
    if guard.closing || guard.thread_count == 0 {
        return napi_closing;
    }
    guard.thread_count += 1;
    napi_ok
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_release_threadsafe_function(
    func: napi_threadsafe_function,
    mode: napi_threadsafe_function_release_mode,
) -> napi_status {
    if func.is_null() {
        return napi_invalid_arg;
    }
    let should_release_handle = {
        let tsfn = &*func;
        let mut guard = tsfn.state.lock().unwrap();
        if guard.thread_count == 0 {
            return napi_invalid_arg;
        }
        guard.thread_count -= 1;
        if mode == napi_tsfn_abort {
            guard.closing = true;
            if !guard.queue.is_empty() {
                guard.queue.clear();
            }
            tsfn.condvar.notify_all();
        }
        let became_zero = guard.thread_count == 0;
        if became_zero {
            guard.closing = true;
            tsfn.condvar.notify_all();
        }
        became_zero
    };
    if should_release_handle {
        let rt_id = (*func).runtime_id;
        drop(Arc::from_raw(func));
        crate::runtime_state::notify_runtime(rt_id);
    }
    napi_ok
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_ref_threadsafe_function(
    env: napi_env,
    func: napi_threadsafe_function,
) -> napi_status {
    check_args!(env, func.is_null());
    (*func).is_refed.store(true, Ordering::SeqCst);
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_unref_threadsafe_function(
    env: napi_env,
    func: napi_threadsafe_function,
) -> napi_status {
    check_args!(env, func.is_null());
    (*func).is_refed.store(false, Ordering::SeqCst);
    (*env).clear_error()
}
