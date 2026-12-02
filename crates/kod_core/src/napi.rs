//! Node-API (N-API) C ABI implementation for loading `.node` native addons via `libloading`.

#![allow(non_camel_case_types)]
#![allow(non_upper_case_globals)]

use libloading::Library;
use mozjs::context::JSContext;
use mozjs::conversions::{jsstr_to_string, ToJSValConvertible};
use mozjs::gc::RootedTraceableBox;
use mozjs::jsapi::{self, Heap, JS_CallArgsFromVp, JS_GetFunctionObject, JS_ObjectIsFunction};
use mozjs::jsval::{
    BooleanValue, DoubleValue, Int32Value, JSVal, NullValue, ObjectValue, PrivateValue,
    UndefinedValue,
};
use mozjs::rooted;
use mozjs::rust::wrappers2::{
    Call, Construct, CurrentGlobalOrNull, GetArrayLength, GetPropertyKeys, IsArray,
    JS_ClearPendingException, JS_DeletePropertyById, JS_GetElement, JS_GetPendingException,
    JS_GetProperty, JS_GetPropertyById, JS_HasInstance, JS_HasProperty, JS_HasPropertyById,
    JS_IdToValue, JS_IsExceptionPending, JS_NewPlainObject, JS_SetElement, JS_SetPendingException,
    JS_SetProperty, JS_SetPropertyById, JS_ValueToId, NewArrayObject1, NewFunctionWithReserved,
    StrictlyEqual,
};
use mozjs::rust::{HandleObject, IdVector};
use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::{HashMap, VecDeque};
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::path::Path;
use std::ptr::{self, NonNull};
use std::rc::{Rc, Weak as RcWeak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

// ============================================================================
// N-API C Types & Constants
// ============================================================================

pub type napi_status = c_int;
pub const napi_ok: napi_status = 0;
pub const napi_invalid_arg: napi_status = 1;
pub const napi_object_expected: napi_status = 2;
pub const napi_string_expected: napi_status = 3;
pub const napi_name_expected: napi_status = 4;
pub const napi_function_expected: napi_status = 5;
pub const napi_number_expected: napi_status = 6;
pub const napi_boolean_expected: napi_status = 7;
pub const napi_array_expected: napi_status = 8;
pub const napi_generic_failure: napi_status = 9;
pub const napi_pending_exception: napi_status = 10;
pub const napi_cancelled: napi_status = 11;
pub const napi_escape_called_twice: napi_status = 12;
pub const napi_handle_scope_mismatch: napi_status = 13;
pub const napi_callback_scope_mismatch: napi_status = 14;
pub const napi_queue_full: napi_status = 15;
pub const napi_closing: napi_status = 16;
pub const napi_bigint_expected: napi_status = 17;
pub const napi_date_expected: napi_status = 18;
pub const napi_arraybuffer_expected: napi_status = 19;
pub const napi_detachable_arraybuffer_expected: napi_status = 20;
pub const napi_would_deadlock: napi_status = 21;
pub const napi_no_external_buffers_allowed: napi_status = 22;
pub const napi_cannot_run_js: napi_status = 23;

pub type napi_valuetype = c_int;
pub const napi_undefined: napi_valuetype = 0;
pub const napi_null: napi_valuetype = 1;
pub const napi_boolean: napi_valuetype = 2;
pub const napi_number: napi_valuetype = 3;
pub const napi_string: napi_valuetype = 4;
pub const napi_symbol: napi_valuetype = 5;
pub const napi_object: napi_valuetype = 6;
pub const napi_function: napi_valuetype = 7;
pub const napi_external: napi_valuetype = 8;
pub const napi_bigint: napi_valuetype = 9;

pub type napi_property_attributes = c_uint;
pub const napi_default: napi_property_attributes = 0;
pub const napi_writable: napi_property_attributes = 1 << 0;
pub const napi_enumerable: napi_property_attributes = 1 << 1;
pub const napi_configurable: napi_property_attributes = 1 << 2;
pub const napi_static: napi_property_attributes = 1 << 10;
pub const napi_default_method: napi_property_attributes = napi_writable | napi_configurable;
pub const napi_default_jsproperty: napi_property_attributes =
    napi_writable | napi_enumerable | napi_configurable;

pub type napi_typedarray_type = c_int;
pub const napi_int8_array: napi_typedarray_type = 0;
pub const napi_uint8_array: napi_typedarray_type = 1;
pub const napi_uint8_clamped_array: napi_typedarray_type = 2;
pub const napi_int16_array: napi_typedarray_type = 3;
pub const napi_uint16_array: napi_typedarray_type = 4;
pub const napi_int32_array: napi_typedarray_type = 5;
pub const napi_uint32_array: napi_typedarray_type = 6;
pub const napi_float32_array: napi_typedarray_type = 7;
pub const napi_float64_array: napi_typedarray_type = 8;
pub const napi_bigint64_array: napi_typedarray_type = 9;
pub const napi_biguint64_array: napi_typedarray_type = 10;

pub const NAPI_AUTO_LENGTH: usize = usize::MAX;

#[repr(C)]
pub struct NapiValueBox {
    rooted: RootedTraceableBox<Heap<JSVal>>,
}

pub type napi_value = *mut NapiValueBox;
pub type napi_env = *mut NapiEnvImpl;
pub type napi_ref = *mut NapiRefImpl;
pub type napi_handle_scope = *mut c_void;
pub type napi_escapable_handle_scope = *mut c_void;
pub type napi_callback_info = *mut NapiCallbackInfoImpl;
pub type napi_deferred = *mut NapiDeferredImpl;
pub type napi_async_work = *mut NapiAsyncWorkImpl;
pub type napi_threadsafe_function = *mut NapiThreadsafeFunctionImpl;

pub type napi_threadsafe_function_release_mode = c_int;
pub const napi_tsfn_release: napi_threadsafe_function_release_mode = 0;
pub const napi_tsfn_abort: napi_threadsafe_function_release_mode = 1;

pub type napi_threadsafe_function_call_mode = c_int;
pub const napi_tsfn_nonblocking: napi_threadsafe_function_call_mode = 0;
pub const napi_tsfn_blocking: napi_threadsafe_function_call_mode = 1;

pub type napi_callback =
    Option<unsafe extern "C" fn(env: napi_env, info: napi_callback_info) -> napi_value>;
pub type napi_addon_register_func =
    Option<unsafe extern "C" fn(env: napi_env, exports: napi_value) -> napi_value>;
pub type napi_finalize = Option<
    unsafe extern "C" fn(env: napi_env, finalize_data: *mut c_void, finalize_hint: *mut c_void),
>;
pub type napi_async_execute_callback =
    Option<unsafe extern "C" fn(env: napi_env, data: *mut c_void)>;
pub type napi_async_complete_callback =
    Option<unsafe extern "C" fn(env: napi_env, status: napi_status, data: *mut c_void)>;
pub type napi_threadsafe_function_call_js = Option<
    unsafe extern "C" fn(
        env: napi_env,
        js_callback: napi_value,
        context: *mut c_void,
        data: *mut c_void,
    ),
>;

#[repr(C)]
pub struct napi_property_descriptor {
    pub utf8name: *const c_char,
    pub name: napi_value,
    pub method: napi_callback,
    pub getter: napi_callback,
    pub setter: napi_callback,
    pub value: napi_value,
    pub attributes: napi_property_attributes,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct napi_extended_error_info {
    pub error_message: *const c_char,
    pub engine_reserved: *mut c_void,
    pub engine_error_code: u32,
    pub error_code: napi_status,
}

#[repr(C)]
pub struct napi_module {
    pub nm_version: c_int,
    pub nm_flags: c_uint,
    pub nm_filename: *const c_char,
    pub nm_register_func: napi_addon_register_func,
    pub nm_modname: *const c_char,
    pub nm_priv: *mut c_void,
    pub reserved: [*mut c_void; 4],
}

struct WeakRefBox {
    obj: UnsafeCell<Heap<*mut jsapi::JSObject>>,
}

struct WeakRefRegistry {
    slots: Vec<RcWeak<WeakRefBox>>,
    registered: bool,
}

impl WeakRefRegistry {
    fn new() -> Self {
        Self {
            slots: Vec::new(),
            registered: false,
        }
    }
}

/// # Safety
/// Invoked by SpiderMonkey GC during weak pointer tracing with a valid `JSTracer` and the
/// boxed `WeakRefRegistry` registered on `NapiEnvImpl` (removed on `NapiEnvImpl::drop`).
unsafe extern "C" fn napi_weak_pointer_zones_cb(trc: *mut jsapi::JSTracer, data: *mut c_void) {
    if data.is_null() || trc.is_null() {
        return;
    }
    let registry = &mut *(data as *mut WeakRefRegistry);
    registry.slots.retain(|weak| {
        let Some(rc) = weak.upgrade() else {
            return false;
        };
        let heap_ptr = rc.obj.get();
        if !(*heap_ptr).get().is_null() {
            let _ = jsapi::JS_UpdateWeakPointerAfterGC(trc, heap_ptr);
        }
        true
    });
}

pub struct NapiRefImpl {
    refcount: u32,
    strong: Option<RootedTraceableBox<Heap<JSVal>>>,
    weak: Option<Rc<WeakRefBox>>,
    primitive_fallback: Option<JSVal>,
}

pub struct NapiCallbackInfoImpl {
    argc: usize,
    argv: Vec<napi_value>,
    this_arg: napi_value,
    new_target: napi_value,
    data: *mut c_void,
}

pub struct NapiDeferredImpl {
    promise: RootedTraceableBox<Heap<*mut jsapi::JSObject>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AsyncWorkPhase {
    Idle,
    Queued,
    Running,
    Cancelled,
    Completed,
}

struct NapiAsyncWorkInner {
    phase: AsyncWorkPhase,
    deleted: bool,
    completion_status: napi_status,
}

pub struct NapiAsyncWorkState {
    env: napi_env,
    cx_id: usize,
    execute: napi_async_execute_callback,
    complete: napi_async_complete_callback,
    data: *mut c_void,
    inner: Mutex<NapiAsyncWorkInner>,
}

// SAFETY: Worker threads only pass `env` and `data` opaquely to the user's `execute` callback
// per the N-API contract; JS completion runs exclusively on the owning JS thread.
unsafe impl Send for NapiAsyncWorkState {}
// SAFETY: Shared via `Arc` between the owning JS thread and the N-API worker pool with `inner` Mutex synchronization.
unsafe impl Sync for NapiAsyncWorkState {}

pub struct NapiAsyncWorkImpl {
    state: Arc<NapiAsyncWorkState>,
}

struct TsfnQueueState {
    queue: VecDeque<SendPtr<c_void>>,
    closing: bool,
    thread_count: usize,
    finalized: bool,
}

pub struct NapiThreadsafeFunctionImpl {
    env: napi_env,
    cx_id: usize,
    func_ref: napi_ref,
    max_queue_size: usize,
    is_refed: AtomicBool,
    state: Mutex<TsfnQueueState>,
    condvar: Condvar,
    thread_finalize_data: *mut c_void,
    thread_finalize_cb: napi_finalize,
    context: *mut c_void,
    call_js_cb: napi_threadsafe_function_call_js,
}

// SAFETY: `env`, `func_ref`, `thread_finalize_data`, and `context` are only dereferenced on the JS
// thread inside `poll_async_work` / N-API entrypoints; cross-thread signaling uses `state`/`condvar`.
unsafe impl Send for NapiThreadsafeFunctionImpl {}
// SAFETY: Shared across producer threads solely to lock `state`, signal `condvar`, and toggle `is_refed`.
unsafe impl Sync for NapiThreadsafeFunctionImpl {}

struct NapiWrapRecord {
    wrap_id: u64,
    native_object: *mut c_void,
    finalize_cb: napi_finalize,
    finalize_hint: *mut c_void,
    env_ptr: napi_env,
    env_alive: Rc<Cell<bool>>,
    finalized: Cell<bool>,
}

/// # Safety
/// Invoked as a SpiderMonkey foreground GC finalizer (`JSCLASS_FOREGROUND_FINALIZE`) for wrap
/// sentinel objects; reserved slot 0 holds a leaked `Rc<NapiWrapRecord>` created by `set_wrap_record`.
unsafe extern "C" fn napi_wrap_sentinel_finalize(
    _gcx: *mut jsapi::JS::GCContext,
    sentinel: *mut jsapi::JSObject,
) {
    if sentinel.is_null() {
        return;
    }
    let mut slot_val = UndefinedValue();
    mozjs::glue::JS_GetReservedSlot(sentinel, 0, &mut slot_val);
    if slot_val.is_undefined() {
        return;
    }
    let raw = slot_val.to_private() as *const NapiWrapRecord;
    let undef = UndefinedValue();
    jsapi::JS_SetReservedSlot(sentinel, 0, &undef);
    if raw.is_null() {
        return;
    }
    let record = Rc::from_raw(raw);
    if !record.finalized.replace(true) && record.env_alive.get() {
        if let Some(cb) = record.finalize_cb {
            cb(record.env_ptr, record.native_object, record.finalize_hint);
        }
    }
}

static NAPI_WRAP_SENTINEL_OPS: jsapi::JSClassOps = jsapi::JSClassOps {
    addProperty: None,
    delProperty: None,
    enumerate: None,
    newEnumerate: None,
    resolve: None,
    mayResolve: None,
    finalize: Some(napi_wrap_sentinel_finalize),
    call: None,
    construct: None,
    trace: None,
};

static NAPI_WRAP_SENTINEL_CLASS: jsapi::JSClass = jsapi::JSClass {
    name: c"NapiWrapSentinel".as_ptr(),
    flags: (1 << jsapi::JSCLASS_RESERVED_SLOTS_SHIFT) | jsapi::JSCLASS_FOREGROUND_FINALIZE,
    cOps: &NAPI_WRAP_SENTINEL_OPS,
    spec: ptr::null(),
    ext: ptr::null(),
    oOps: ptr::null(),
};

#[derive(Copy, Clone)]
struct SendPtr<T>(*mut T);
// SAFETY: Used solely to pass opaque N-API handle/context pointers across threads; points to
// objects synchronized on the owning JS thread or protected by an external mutex.
unsafe impl<T> Send for SendPtr<T> {}

#[derive(Default)]
struct AsyncWorkRegistry {
    in_flight_by_cx: HashMap<usize, usize>,
    completed: VecDeque<(Arc<NapiAsyncWorkState>, usize)>,
}

struct NapiAsyncPool {
    queue: Mutex<VecDeque<Arc<NapiAsyncWorkState>>>,
    condvar: Condvar,
}

static NAPI_ASYNC_REGISTRY: OnceLock<Mutex<AsyncWorkRegistry>> = OnceLock::new();
static NAPI_ASYNC_POOL: OnceLock<NapiAsyncPool> = OnceLock::new();
static ACTIVE_TSFNS: OnceLock<Mutex<Vec<Arc<NapiThreadsafeFunctionImpl>>>> = OnceLock::new();

fn async_registry() -> &'static Mutex<AsyncWorkRegistry> {
    NAPI_ASYNC_REGISTRY.get_or_init(|| Mutex::new(AsyncWorkRegistry::default()))
}

fn async_pool_worker_count() -> usize {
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
                    }
                });
        }
        pool
    })
}

fn active_tsfns() -> &'static Mutex<Vec<Arc<NapiThreadsafeFunctionImpl>>> {
    ACTIVE_TSFNS.get_or_init(|| Mutex::new(Vec::new()))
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

struct NapiScope {
    // Heap-boxed individually so raw `napi_value` pointers remain stable across Vec reallocations.
    #[allow(clippy::vec_box)]
    values: Vec<Box<NapiValueBox>>,
    escapable: bool,
    escaped: bool,
}

#[derive(Clone, Copy)]
struct NapiCallbackEntry {
    env: napi_env,
    cb: unsafe extern "C" fn(napi_env, napi_callback_info) -> napi_value,
    data: *mut c_void,
}

pub struct NapiEnvImpl {
    cx: *mut jsapi::JSContext,
    scopes: RefCell<Vec<NapiScope>>,
    // Holds escaped handles when an escapable scope has no enclosing parent scope.
    #[allow(clippy::vec_box)]
    root_escaped: RefCell<Vec<Box<NapiValueBox>>>,
    last_error: UnsafeCell<napi_extended_error_info>,
    last_error_msg: RefCell<CString>,
    callbacks: RefCell<HashMap<u32, NapiCallbackEntry>>,
    next_cb_id: Cell<u32>,
    wraps: RefCell<HashMap<u64, Rc<NapiWrapRecord>>>,
    next_wrap_id: Cell<u64>,
    // Internal WeakMap (never exposed to JS) mapping wrapped JSObjects -> sentinel GC object
    wrap_map: RefCell<Option<RootedTraceableBox<Heap<*mut jsapi::JSObject>>>>,
    weak_registry: UnsafeCell<Box<WeakRefRegistry>>,
    env_alive: Rc<Cell<bool>>,
}

impl Drop for NapiEnvImpl {
    fn drop(&mut self) {
        let self_ptr = self as *mut NapiEnvImpl;
        let records: Vec<Rc<NapiWrapRecord>> =
            self.wraps.get_mut().drain().map(|(_, v)| v).collect();
        for rec in records {
            if !rec.finalized.replace(true) {
                if let Some(cb) = rec.finalize_cb {
                    // SAFETY: Invokes registered C finalizer while `self_ptr` and `rec.native_object`
                    // remain valid during `NapiEnvImpl` teardown.
                    unsafe {
                        cb(self_ptr, rec.native_object, rec.finalize_hint);
                    }
                }
            }
        }
        self.env_alive.set(false);
        let cx_id = self.cx as usize;
        {
            let mut reg = async_registry().lock().unwrap();
            reg.in_flight_by_cx.remove(&cx_id);
            reg.completed.retain(|(_, item_cx_id)| *item_cx_id != cx_id);
        }
        let orphaned_tsfns: Vec<Arc<NapiThreadsafeFunctionImpl>> = {
            let mut list = active_tsfns().lock().unwrap();
            let mut owned = Vec::new();
            let mut i = 0;
            while i < list.len() {
                if list[i].cx_id == cx_id {
                    owned.push(list.swap_remove(i));
                } else {
                    i += 1;
                }
            }
            owned
        };
        for tsfn in orphaned_tsfns {
            tsfn.is_refed.store(false, Ordering::SeqCst);
            let mut guard = tsfn.state.lock().unwrap();
            guard.closing = true;
            guard.queue.clear();
            guard.finalized = true;
            tsfn.condvar.notify_all();
        }
        if self.weak_registry.get_mut().registered {
            // SAFETY: Unregisters the weak pointer zone callback before dropping `weak_registry`.
            unsafe {
                jsapi::JS_RemoveWeakPointerZonesCallback(self.cx, Some(napi_weak_pointer_zones_cb));
            }
            self.weak_registry.get_mut().registered = false;
        }
    }
}

impl NapiEnvImpl {
    fn new(cx: *mut jsapi::JSContext) -> Self {
        Self {
            cx,
            scopes: RefCell::new(Vec::new()),
            root_escaped: RefCell::new(Vec::new()),
            last_error: UnsafeCell::new(napi_extended_error_info {
                error_message: ptr::null(),
                engine_reserved: ptr::null_mut(),
                engine_error_code: 0,
                error_code: napi_ok,
            }),
            last_error_msg: RefCell::new(CString::new("").unwrap()),
            callbacks: RefCell::new(HashMap::new()),
            next_cb_id: Cell::new(1),
            wraps: RefCell::new(HashMap::new()),
            next_wrap_id: Cell::new(1),
            wrap_map: RefCell::new(None),
            weak_registry: UnsafeCell::new(Box::new(WeakRefRegistry::new())),
            env_alive: Rc::new(Cell::new(true)),
        }
    }

    /// # Safety
    /// Must be called on the active JS thread with a non-null `JSObject` belonging to `self.cx`.
    unsafe fn register_weak_object(&self, obj: *mut jsapi::JSObject) -> Rc<WeakRefBox> {
        let reg = &mut **self.weak_registry.get();
        if !reg.registered {
            let reg_ptr = (reg as *mut WeakRefRegistry).cast::<c_void>();
            if jsapi::JS_AddWeakPointerZonesCallback(
                self.cx,
                Some(napi_weak_pointer_zones_cb),
                reg_ptr,
            ) {
                reg.registered = true;
            }
        }
        let slot = Rc::new(WeakRefBox {
            obj: UnsafeCell::new(Heap::default()),
        });
        (*slot.obj.get()).set(obj);
        reg.slots.push(Rc::downgrade(&slot));
        slot
    }

    /// # Safety
    /// Must be called on the active JS thread while `self.cx` is inside a valid realm.
    unsafe fn ensure_wrap_map(&self) -> Result<*mut jsapi::JSObject, napi_status> {
        if let Some(ref wm) = *self.wrap_map.borrow() {
            return Ok(wm.get());
        }
        let wm = jsapi::JS::NewWeakMapObject(self.cx);
        if wm.is_null() {
            return Err(self.set_error(napi_generic_failure, "Failed to create wrap WeakMap"));
        }
        *self.wrap_map.borrow_mut() = Some(RootedTraceableBox::from_box(Heap::boxed(wm)));
        Ok(wm)
    }

    /// # Safety
    /// Must be called on the active JS thread with a valid `JSObject` pointer.
    unsafe fn get_wrap_id(&self, obj: *mut jsapi::JSObject) -> Result<Option<u64>, napi_status> {
        let Some(wm_ptr) = self.wrap_map.borrow().as_ref().map(|w| w.get()) else {
            return Ok(None);
        };
        let raw_cx = self.cx;
        let mut cx = self.js_cx();
        rooted!(in(raw_cx) let wm_root = wm_ptr);
        let mut realm = mozjs::realm::AutoRealm::new_from_handle(&mut cx, wm_root.handle());
        rooted!(in(raw_cx) let mut key_obj = obj);
        if !mozjs::rust::wrappers2::JS_WrapObject(&mut realm, key_obj.handle_mut()) {
            return Err(self.set_error(napi_generic_failure, "Failed to wrap object for WeakMap"));
        }
        rooted!(in(raw_cx) let key_val = ObjectValue(key_obj.get()));
        rooted!(in(raw_cx) let mut out_val = UndefinedValue());
        if !jsapi::JS::GetWeakMapEntry(
            realm.raw_cx(),
            wm_root.handle().into(),
            key_val.handle().into(),
            out_val.handle_mut().into(),
        ) {
            return Err(self.set_error(napi_generic_failure, "Failed to query wrap WeakMap"));
        }
        if out_val.get().is_object() {
            let sentinel = out_val.get().to_object();
            let mut slot_val = UndefinedValue();
            mozjs::glue::JS_GetReservedSlot(sentinel, 0, &mut slot_val);
            if !slot_val.is_undefined() {
                let raw = slot_val.to_private() as *const NapiWrapRecord;
                if !raw.is_null() {
                    let rec = &*raw;
                    if !rec.finalized.get() {
                        return Ok(Some(rec.wrap_id));
                    }
                }
            }
        }
        Ok(None)
    }

    /// # Safety
    /// Must be called on the active JS thread with a valid `JSObject` pointer.
    unsafe fn set_wrap_record(
        &self,
        obj: *mut jsapi::JSObject,
        record: Option<Rc<NapiWrapRecord>>,
    ) -> Result<(), napi_status> {
        let wm_ptr = self.ensure_wrap_map()?;
        let raw_cx = self.cx;
        let mut cx = self.js_cx();
        rooted!(in(raw_cx) let wm_root = wm_ptr);
        let mut realm = mozjs::realm::AutoRealm::new_from_handle(&mut cx, wm_root.handle());
        rooted!(in(raw_cx) let mut key_obj = obj);
        if !mozjs::rust::wrappers2::JS_WrapObject(&mut realm, key_obj.handle_mut()) {
            return Err(self.set_error(napi_generic_failure, "Failed to wrap object for WeakMap"));
        }
        rooted!(in(raw_cx) let key_val = ObjectValue(key_obj.get()));
        rooted!(in(raw_cx) let mut val = UndefinedValue());
        if let Some(ref rec) = record {
            let sentinel = jsapi::JS_NewObject(realm.raw_cx(), &NAPI_WRAP_SENTINEL_CLASS);
            if sentinel.is_null() {
                return Err(
                    self.set_error(napi_generic_failure, "Failed to allocate wrap sentinel")
                );
            }
            let raw_rec = Rc::into_raw(Rc::clone(rec)) as *const c_void;
            let slot_val = PrivateValue(raw_rec);
            jsapi::JS_SetReservedSlot(sentinel, 0, &slot_val);
            val.set(ObjectValue(sentinel));
        }
        if !jsapi::JS::SetWeakMapEntry(
            realm.raw_cx(),
            wm_root.handle().into(),
            key_val.handle().into(),
            val.handle().into(),
        ) {
            if let Some(ref rec) = record {
                rec.finalized.set(true);
            }
            return Err(self.set_error(napi_generic_failure, "Failed to update wrap WeakMap"));
        }
        Ok(())
    }

    fn set_error(&self, code: napi_status, msg: &str) -> napi_status {
        let cstr = CString::new(msg).unwrap_or_else(|_| CString::new("N-API error").unwrap());
        let ptr = cstr.as_ptr();
        *self.last_error_msg.borrow_mut() = cstr;
        // SAFETY: `NapiEnvImpl` methods execute solely on the single owning JS thread,
        // so mutating `last_error` briefly here never aliases an active `&mut`.
        unsafe {
            let err = &mut *self.last_error.get();
            err.error_message = ptr;
            err.error_code = code;
        }
        code
    }

    fn clear_error(&self) -> napi_status {
        // SAFETY: Executed solely on the single owning JS thread without overlapping borrows.
        unsafe {
            let err = &mut *self.last_error.get();
            err.error_message = ptr::null();
            err.error_code = napi_ok;
        }
        napi_ok
    }

    fn register_callback(&self, entry: NapiCallbackEntry) -> u32 {
        let cb_id = self.next_cb_id.get();
        self.next_cb_id.set(cb_id.wrapping_add(1));
        self.callbacks.borrow_mut().insert(cb_id, entry);
        cb_id
    }

    fn get_callback(&self, cb_id: u32) -> Option<NapiCallbackEntry> {
        self.callbacks.borrow().get(&cb_id).copied()
    }

    fn push_scope(&self, escapable: bool) -> *mut c_void {
        let mut scopes = self.scopes.borrow_mut();
        scopes.push(NapiScope {
            values: Vec::new(),
            escapable,
            escaped: false,
        });
        scopes.len() as *mut c_void
    }

    fn pop_scope(&self, scope: *mut c_void) -> napi_status {
        let expected_len = scope as usize;
        let mismatch = {
            let mut scopes = self.scopes.borrow_mut();
            if expected_len == 0 || scopes.len() != expected_len {
                true
            } else {
                scopes.pop();
                false
            }
        };
        if mismatch {
            return self.set_error(napi_handle_scope_mismatch, "Handle scope mismatch");
        }
        napi_ok
    }

    /// # Safety
    /// Must be called on the active JS thread while `self.cx` is valid.
    unsafe fn alloc_value(&self, val: JSVal) -> napi_value {
        let boxed = Box::new(NapiValueBox {
            rooted: RootedTraceableBox::from_box(Heap::boxed(val)),
        });
        let raw = &*boxed as *const NapiValueBox as *mut NapiValueBox;
        let mut scopes = self.scopes.borrow_mut();
        if let Some(top) = scopes.last_mut() {
            top.values.push(boxed);
        } else {
            scopes.push(NapiScope {
                values: vec![boxed],
                escapable: false,
                escaped: false,
            });
        }
        raw
    }

    /// # Safety
    /// `escapee` must be a non-null `napi_value` allocated in `self.cx` and still alive in `scope`.
    unsafe fn escape_handle(
        &self,
        scope: napi_escapable_handle_scope,
        escapee: napi_value,
    ) -> Result<napi_value, napi_status> {
        let idx = scope as usize;
        let mut scopes = self.scopes.borrow_mut();
        if idx == 0 || idx > scopes.len() {
            drop(scopes);
            return Err(self.set_error(napi_handle_scope_mismatch, "Escapable scope mismatch"));
        }
        let s = &mut scopes[idx - 1];
        if !s.escapable {
            drop(scopes);
            return Err(self.set_error(napi_handle_scope_mismatch, "Scope is not escapable"));
        }
        if s.escaped {
            drop(scopes);
            return Err(self.set_error(napi_escape_called_twice, "napi_escape_handle called twice"));
        }
        s.escaped = true;
        let val = (*escapee).rooted.get();
        let boxed = Box::new(NapiValueBox {
            rooted: RootedTraceableBox::from_box(Heap::boxed(val)),
        });
        let raw = &*boxed as *const NapiValueBox as *mut NapiValueBox;
        if idx >= 2 {
            scopes[idx - 2].values.push(boxed);
        } else {
            self.root_escaped.borrow_mut().push(boxed);
        }
        Ok(raw)
    }

    /// # Safety
    /// `self.cx` must be non-null and invoked exclusively on the owning JS thread.
    unsafe fn js_cx(&self) -> JSContext {
        JSContext::from_ptr(NonNull::new_unchecked(self.cx))
    }

    /// # Safety
    /// `self.cx` must be non-null and invoked exclusively on the owning JS thread.
    unsafe fn check_pending_exception(&self) -> Result<(), napi_status> {
        let cx = self.js_cx();
        if JS_IsExceptionPending(&cx) {
            return Err(self.set_error(napi_pending_exception, "Exception is pending"));
        }
        Ok(())
    }
}

macro_rules! check_args {
    ($env:expr $(, $cond:expr)+ $(,)?) => {
        if $env.is_null() {
            return napi_invalid_arg;
        }
        $(
            if $cond {
                return (*$env).set_error(napi_invalid_arg, "Invalid argument");
            }
        )+
    };
}

thread_local! {
    static NAPI_ENVS: RefCell<HashMap<usize, *mut NapiEnvImpl>> = RefCell::new(HashMap::new());
    static LAST_REGISTERED_MODULE: RefCell<Option<*const napi_module>> = const { RefCell::new(None) };
    static LOADED_LIBRARIES: RefCell<Vec<Library>> = const { RefCell::new(Vec::new()) };
}

fn get_or_create_env(cx: *mut jsapi::JSContext) -> napi_env {
    NAPI_ENVS.with(|envs| {
        let mut map = envs.borrow_mut();
        if let Some(&env) = map.get(&(cx as usize)) {
            return env;
        }
        let env = Box::into_raw(Box::new(NapiEnvImpl::new(cx)));
        map.insert(cx as usize, env);
        env
    })
}

/// # Safety
/// `v` must be null or a valid live `napi_value` box from the active `NapiEnvImpl`.
unsafe fn unwrap_val(v: napi_value) -> Option<JSVal> {
    if v.is_null() {
        None
    } else {
        Some((*v).rooted.get())
    }
}

/// # Safety
/// `env` must be active on the JS thread; `msg` and `code` must be null or valid NUL-terminated C strings.
unsafe fn make_js_error(
    env: &NapiEnvImpl,
    ctor_name: &[u8],
    msg: *const c_char,
    code: *const c_char,
) -> JSVal {
    let raw_cx = env.cx;
    let mut cx = env.js_cx();
    let msg_str = if msg.is_null() {
        String::new()
    } else {
        CStr::from_ptr(msg).to_string_lossy().into_owned()
    };
    rooted!(in(raw_cx) let global = CurrentGlobalOrNull(&cx));
    rooted!(in(raw_cx) let mut ctor_val = UndefinedValue());
    if !global.get().is_null() {
        JS_GetProperty(
            &mut cx,
            global.handle(),
            ctor_name.as_ptr() as *const c_char,
            ctor_val.handle_mut(),
        );
    }
    rooted!(in(raw_cx) let mut msg_val = UndefinedValue());
    msg_str.to_jsval(&mut cx, msg_val.handle_mut());

    rooted!(in(raw_cx) let mut err_obj = ptr::null_mut::<jsapi::JSObject>());
    if ctor_val.get().is_object() {
        rooted!(in(raw_cx) let new_target = ctor_val.get().to_object());
        let args_arr = [msg_val.get()];
        let args = jsapi::HandleValueArray {
            length_: 1,
            elements_: args_arr.as_ptr() as *mut JSVal,
        };
        let _ = Construct(
            &mut cx,
            ctor_val.handle(),
            new_target.handle(),
            &args,
            err_obj.handle_mut(),
        );
    }
    if err_obj.get().is_null() {
        err_obj.set(JS_NewPlainObject(&mut cx));
        let _ = JS_SetProperty(
            &mut cx,
            err_obj.handle(),
            c"message".as_ptr(),
            msg_val.handle(),
        );
    }
    if !code.is_null() {
        let code_str = CStr::from_ptr(code).to_string_lossy().into_owned();
        rooted!(in(raw_cx) let mut code_val = UndefinedValue());
        code_str.to_jsval(&mut cx, code_val.handle_mut());
        let _ = JS_SetProperty(
            &mut cx,
            err_obj.handle(),
            c"code".as_ptr(),
            code_val.handle(),
        );
    }
    ObjectValue(err_obj.get())
}

// ============================================================================
// JS -> N-API Callback Trampoline
// ============================================================================

static NAPI_INSTANCE_CLASS: jsapi::JSClass = jsapi::JSClass {
    name: c"Object".as_ptr(),
    flags: 0,
    cOps: ptr::null(),
    spec: ptr::null(),
    ext: ptr::null(),
    oOps: ptr::null(),
};

/// # Safety
/// SpiderMonkey `JSNative` entrypoint: `raw_cx` and `vp` must point to an active SM call frame.
unsafe extern "C" fn napi_js_trampoline(
    raw_cx: *mut jsapi::JSContext,
    argc: c_uint,
    vp: *mut JSVal,
) -> bool {
    let cx = JSContext::from_ptr(NonNull::new_unchecked(raw_cx));
    let args = JS_CallArgsFromVp(argc, vp);

    rooted!(in(raw_cx) let callee = args.callee());
    if !jsapi::js::FunctionHasNativeReserved(callee.get()) {
        *vp = UndefinedValue();
        return true;
    }
    let cb_id_val = *jsapi::js::GetFunctionNativeReserved(callee.get(), 0);
    if !cb_id_val.is_number() {
        *vp = UndefinedValue();
        return true;
    }
    let cb_id = cb_id_val.to_number() as u32;
    let env_ptr = get_or_create_env(raw_cx);
    let env = &*env_ptr;

    let entry = match env.get_callback(cb_id) {
        Some(e) => e,
        None => {
            *vp = UndefinedValue();
            return true;
        }
    };

    let scope = env.push_scope(false);
    let mut argv = Vec::with_capacity(argc as usize);
    for i in 0..(argc as usize) {
        let v = args.get(i as u32).get();
        argv.push(env.alloc_value(v));
    }
    let is_constructing = args.is_constructing();
    let new_target_val = if is_constructing {
        args.new_target().get()
    } else {
        UndefinedValue()
    };
    let this_val = if is_constructing {
        let instance = jsapi::JS_NewObjectForConstructor(raw_cx, &NAPI_INSTANCE_CLASS, &args);
        if instance.is_null() {
            let _ = env.pop_scope(scope);
            return false;
        }
        ObjectValue(instance)
    } else {
        args.thisv().get()
    };
    let this_arg = env.alloc_value(this_val);
    let new_target = env.alloc_value(new_target_val);

    let mut cb_info = NapiCallbackInfoImpl {
        argc: argc as usize,
        argv,
        this_arg,
        new_target,
        data: entry.data,
    };

    let ret = (entry.cb)(entry.env, &mut cb_info as *mut NapiCallbackInfoImpl);

    let pending = JS_IsExceptionPending(&cx);
    if pending {
        let _ = env.pop_scope(scope);
        return false;
    }

    let ret_val = unwrap_val(ret).unwrap_or_else(UndefinedValue);
    *vp = if is_constructing && !ret_val.is_object() {
        unwrap_val(this_arg).unwrap_or(this_val)
    } else {
        ret_val
    };
    let _ = env.pop_scope(scope);
    true
}

// ============================================================================
// Native `dlopen` Entrypoint for KodKodJS
// ============================================================================

/// Load a `.node` N-API shared library and initialize it against `exports_obj`.
/// # Safety
/// Caller must pass valid SpiderMonkey context and JS object pointers on the active JS thread.
pub unsafe fn dlopen_node_addon(
    raw_cx: *mut jsapi::JSContext,
    filename: &str,
    exports_obj: *mut jsapi::JSObject,
) -> Result<JSVal, String> {
    let path = Path::new(filename);
    if !path.exists() {
        return Err(format!("Cannot find native addon '{}'", filename));
    }

    LAST_REGISTERED_MODULE.with(|slot| *slot.borrow_mut() = None);

    let lib = Library::new(path).map_err(|e| format!("dlopen('{}') failed: {}", filename, e))?;

    let registered_mod = LAST_REGISTERED_MODULE.with(|slot| slot.borrow_mut().take());

    let register_fn: unsafe extern "C" fn(napi_env, napi_value) -> napi_value = if let Some(
        mod_ptr,
    ) =
        registered_mod
    {
        if mod_ptr.is_null() {
            return Err(format!(
                "Addon '{}' registered a null napi_module",
                filename
            ));
        }
        match (*mod_ptr).nm_register_func {
            Some(f) => f,
            None => {
                return Err(format!("Addon '{}' has no nm_register_func", filename));
            }
        }
    } else {
        let sym: libloading::Symbol<unsafe extern "C" fn(napi_env, napi_value) -> napi_value> =
                lib.get(b"napi_register_module_v1\0")
                    .map_err(|e| format!("Addon '{}' did not call napi_module_register and has no napi_register_module_v1: {}", filename, e))?;
        *sym
    };

    LOADED_LIBRARIES.with(|libs| libs.borrow_mut().push(lib));

    let env_ptr = get_or_create_env(raw_cx);
    let env = &*env_ptr;
    let scope = env.push_scope(false);

    let exports_val = env.alloc_value(ObjectValue(exports_obj));
    let result_val = register_fn(env_ptr, exports_val);

    let cx = JSContext::from_ptr(NonNull::new_unchecked(raw_cx));
    if JS_IsExceptionPending(&cx) {
        let _ = env.pop_scope(scope);
        return Err("Exception thrown during native addon initialization".to_string());
    }

    let js_res = unwrap_val(result_val).unwrap_or_else(|| ObjectValue(exports_obj));
    let _ = env.pop_scope(scope);
    Ok(js_res)
}

// ============================================================================
// N-API C ABI Exported Functions
// ============================================================================

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_module_register(mod_ptr: *const napi_module) {
    LAST_REGISTERED_MODULE.with(|slot| {
        *slot.borrow_mut() = Some(mod_ptr);
    });
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_open_handle_scope(
    env: napi_env,
    result: *mut napi_handle_scope,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    *result = env_ref.push_scope(false);
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_close_handle_scope(
    env: napi_env,
    scope: napi_handle_scope,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    (*env).pop_scope(scope)
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_open_escapable_handle_scope(
    env: napi_env,
    result: *mut napi_escapable_handle_scope,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    *result = env_ref.push_scope(true);
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_close_escapable_handle_scope(
    env: napi_env,
    scope: napi_escapable_handle_scope,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    (*env).pop_scope(scope)
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_escape_handle(
    env: napi_env,
    scope: napi_escapable_handle_scope,
    escapee: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, escapee.is_null(), result.is_null());
    let env_ref = &*env;
    match env_ref.escape_handle(scope, escapee) {
        Ok(raw) => {
            *result = raw;
            env_ref.clear_error()
        }
        Err(st) => st,
    }
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_undefined(env: napi_env, result: *mut napi_value) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).alloc_value(UndefinedValue());
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_null(env: napi_env, result: *mut napi_value) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).alloc_value(NullValue());
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_boolean(
    env: napi_env,
    value: bool,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).alloc_value(BooleanValue(value));
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_global(env: napi_env, result: *mut napi_value) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let cx = env_ref.js_cx();
    let global = CurrentGlobalOrNull(&cx);
    if global.is_null() {
        return env_ref.set_error(napi_generic_failure, "No global object");
    }
    *result = env_ref.alloc_value(ObjectValue(global));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_int32(
    env: napi_env,
    value: i32,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).alloc_value(Int32Value(value));
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_uint32(
    env: napi_env,
    value: u32,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let jsval = if value <= i32::MAX as u32 {
        Int32Value(value as i32)
    } else {
        DoubleValue(value as f64)
    };
    *result = (*env).alloc_value(jsval);
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_int64(
    env: napi_env,
    value: i64,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).alloc_value(DoubleValue(value as f64));
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_double(
    env: napi_env,
    value: f64,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).alloc_value(DoubleValue(value));
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_string_utf8(
    env: napi_env,
    str_ptr: *const c_char,
    length: usize,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null(), str_ptr.is_null() && length != 0);
    let env_ref = &*env;
    let s = if str_ptr.is_null() {
        String::new()
    } else if length == NAPI_AUTO_LENGTH {
        CStr::from_ptr(str_ptr).to_string_lossy().into_owned()
    } else {
        let bytes = std::slice::from_raw_parts(str_ptr as *const u8, length);
        String::from_utf8_lossy(bytes).into_owned()
    };
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let mut rval = UndefinedValue());
    s.to_jsval(&mut cx, rval.handle_mut());
    *result = env_ref.alloc_value(rval.get());
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_object(env: napi_env, result: *mut napi_value) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let mut cx = env_ref.js_cx();
    let obj = JS_NewPlainObject(&mut cx);
    if obj.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create object");
    }
    *result = env_ref.alloc_value(ObjectValue(obj));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_array(env: napi_env, result: *mut napi_value) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let mut cx = env_ref.js_cx();
    let arr = NewArrayObject1(&mut cx, 0);
    if arr.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create array");
    }
    *result = env_ref.alloc_value(ObjectValue(arr));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_array_with_length(
    env: napi_env,
    length: usize,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let mut cx = env_ref.js_cx();
    let arr = NewArrayObject1(&mut cx, length);
    if arr.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create array");
    }
    *result = env_ref.alloc_value(ObjectValue(arr));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_function(
    env: napi_env,
    utf8name: *const c_char,
    length: usize,
    cb: napi_callback,
    data: *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null(), cb.is_none());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let name_cstr = if utf8name.is_null() {
        CString::new("").unwrap()
    } else if length == NAPI_AUTO_LENGTH {
        CStr::from_ptr(utf8name).to_owned()
    } else {
        let bytes = std::slice::from_raw_parts(utf8name as *const u8, length);
        CString::new(bytes).unwrap_or_else(|_| CString::new("").unwrap())
    };

    let cb_id = env_ref.register_callback(NapiCallbackEntry {
        env,
        cb: cb.unwrap(),
        data,
    });

    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    let fun = NewFunctionWithReserved(&mut cx, Some(napi_js_trampoline), 0, 0, name_cstr.as_ptr());
    if fun.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create function");
    }
    rooted!(in(raw_cx) let fun_obj = JS_GetFunctionObject(fun));
    if fun_obj.get().is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to get function object");
    }
    rooted!(in(raw_cx) let id_val = DoubleValue(cb_id as f64));
    jsapi::js::SetFunctionNativeReserved(fun_obj.get(), 0, &id_val.get());

    *result = env_ref.alloc_value(ObjectValue(fun_obj.get()));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_error(
    env: napi_env,
    code: napi_value,
    msg: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let cx = env_ref.js_cx();
    let msg_val = unwrap_val(msg).unwrap_or_else(UndefinedValue);
    let msg_str = if msg_val.is_string() {
        jsstr_to_string(&cx, NonNull::new_unchecked(msg_val.to_string()))
    } else {
        String::new()
    };
    let msg_cstr = CString::new(msg_str).unwrap_or_default();
    let code_cstr = if let Some(cv) = unwrap_val(code) {
        if cv.is_string() {
            Some(
                CString::new(jsstr_to_string(&cx, NonNull::new_unchecked(cv.to_string())))
                    .unwrap_or_default(),
            )
        } else {
            None
        }
    } else {
        None
    };
    let err_val = make_js_error(
        env_ref,
        b"Error\0",
        msg_cstr.as_ptr(),
        code_cstr
            .as_ref()
            .map(|c| c.as_ptr())
            .unwrap_or(ptr::null()),
    );
    *result = env_ref.alloc_value(err_val);
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_type_error(
    env: napi_env,
    code: napi_value,
    msg: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let cx = env_ref.js_cx();
    let msg_val = unwrap_val(msg).unwrap_or_else(UndefinedValue);
    let msg_str = if msg_val.is_string() {
        jsstr_to_string(&cx, NonNull::new_unchecked(msg_val.to_string()))
    } else {
        String::new()
    };
    let msg_cstr = CString::new(msg_str).unwrap_or_default();
    let code_cstr = if let Some(cv) = unwrap_val(code) {
        if cv.is_string() {
            Some(
                CString::new(jsstr_to_string(&cx, NonNull::new_unchecked(cv.to_string())))
                    .unwrap_or_default(),
            )
        } else {
            None
        }
    } else {
        None
    };
    let err_val = make_js_error(
        env_ref,
        b"TypeError\0",
        msg_cstr.as_ptr(),
        code_cstr
            .as_ref()
            .map(|c| c.as_ptr())
            .unwrap_or(ptr::null()),
    );
    *result = env_ref.alloc_value(err_val);
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_typeof(
    env: napi_env,
    value: napi_value,
    result: *mut napi_valuetype,
) -> napi_status {
    check_args!(env, result.is_null());
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return (*env).set_error(napi_invalid_arg, "Null napi_value"),
    };
    *result = if val.is_undefined() {
        napi_undefined
    } else if val.is_null() {
        napi_null
    } else if val.is_boolean() {
        napi_boolean
    } else if val.is_number() {
        napi_number
    } else if val.is_string() {
        napi_string
    } else if val.is_symbol() {
        napi_symbol
    } else if val.is_bigint() {
        napi_bigint
    } else if val.is_object() {
        if JS_ObjectIsFunction(val.to_object()) {
            napi_function
        } else {
            napi_object
        }
    } else {
        napi_undefined
    };
    (*env).clear_error()
}

fn ecma_to_uint32(n: f64) -> u32 {
    if !n.is_finite() || n == 0.0 {
        return 0;
    }
    let two32 = 4_294_967_296.0_f64;
    let mut rem = n.trunc() % two32;
    if rem < 0.0 {
        rem += two32;
    }
    if rem >= two32 {
        rem = 0.0;
    }
    rem as u32
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_value_int32(
    env: napi_env,
    value: napi_value,
    result: *mut i32,
) -> napi_status {
    check_args!(env, result.is_null());
    let val = match unwrap_val(value) {
        Some(v) if v.is_number() => v,
        _ => return (*env).set_error(napi_number_expected, "Expected number"),
    };
    *result = if val.is_int32() {
        val.to_int32()
    } else {
        ecma_to_uint32(val.to_number()) as i32
    };
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_value_uint32(
    env: napi_env,
    value: napi_value,
    result: *mut u32,
) -> napi_status {
    check_args!(env, result.is_null());
    let val = match unwrap_val(value) {
        Some(v) if v.is_number() => v,
        _ => return (*env).set_error(napi_number_expected, "Expected number"),
    };
    *result = if val.is_int32() {
        val.to_int32() as u32
    } else {
        ecma_to_uint32(val.to_number())
    };
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_value_int64(
    env: napi_env,
    value: napi_value,
    result: *mut i64,
) -> napi_status {
    check_args!(env, result.is_null());
    let val = match unwrap_val(value) {
        Some(v) if v.is_number() => v,
        _ => return (*env).set_error(napi_number_expected, "Expected number"),
    };
    *result = if val.is_int32() {
        val.to_int32() as i64
    } else {
        val.to_number() as i64
    };
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_value_double(
    env: napi_env,
    value: napi_value,
    result: *mut f64,
) -> napi_status {
    check_args!(env, result.is_null());
    let val = match unwrap_val(value) {
        Some(v) if v.is_number() => v,
        _ => return (*env).set_error(napi_number_expected, "Expected number"),
    };
    *result = val.to_number();
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_value_bool(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let val = match unwrap_val(value) {
        Some(v) if v.is_boolean() => v,
        _ => return (*env).set_error(napi_boolean_expected, "Expected boolean"),
    };
    *result = val.to_boolean();
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_value_string_utf8(
    env: napi_env,
    value: napi_value,
    buf: *mut c_char,
    bufsize: usize,
    result: *mut usize,
) -> napi_status {
    check_args!(env, buf.is_null() && result.is_null());
    let val = match unwrap_val(value) {
        Some(v) if v.is_string() => v,
        _ => return (*env).set_error(napi_string_expected, "Expected string"),
    };
    let cx = (*env).js_cx();
    let s = jsstr_to_string(&cx, NonNull::new_unchecked(val.to_string()));
    let bytes = s.as_bytes();
    if buf.is_null() {
        *result = bytes.len();
    } else if bufsize > 0 {
        let mut to_copy = bytes.len().min(bufsize - 1);
        while to_copy > 0 && !s.is_char_boundary(to_copy) {
            to_copy -= 1;
        }
        ptr::copy_nonoverlapping(bytes.as_ptr(), buf as *mut u8, to_copy);
        *(buf as *mut u8).add(to_copy) = 0;
        if !result.is_null() {
            *result = to_copy;
        }
    } else if !result.is_null() {
        *result = 0;
    }
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_cb_info(
    env: napi_env,
    cbinfo: napi_callback_info,
    argc: *mut usize,
    argv: *mut napi_value,
    this_arg: *mut napi_value,
    data: *mut *mut c_void,
) -> napi_status {
    check_args!(env, cbinfo.is_null());
    let info = &*cbinfo;
    if !argc.is_null() {
        let max_args = *argc;
        let to_copy = max_args.min(info.argc);
        if !argv.is_null() {
            for (i, &arg) in info.argv.iter().take(to_copy).enumerate() {
                *argv.add(i) = arg;
            }
            for i in to_copy..max_args {
                *argv.add(i) = (*env).alloc_value(UndefinedValue());
            }
        }
        *argc = info.argc;
    }
    if !this_arg.is_null() {
        *this_arg = info.this_arg;
    }
    if !data.is_null() {
        *data = info.data;
    }
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_set_named_property(
    env: napi_env,
    object: napi_value,
    utf8name: *const c_char,
    value: napi_value,
) -> napi_status {
    check_args!(env, utf8name.is_null());
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let val = unwrap_val(value).unwrap_or_else(UndefinedValue);
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let obj_root = obj_val);
    rooted!(in(raw_cx) let val_root = val);
    let ok = JS_SetProperty(&mut cx, obj_root.handle(), utf8name, val_root.handle());
    if !ok {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return (*env).set_error(napi_generic_failure, "Failed to set property");
    }
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_named_property(
    env: napi_env,
    object: napi_value,
    utf8name: *const c_char,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, utf8name.is_null(), result.is_null());
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let obj_root = obj_val);
    rooted!(in(raw_cx) let mut rval = UndefinedValue());
    let ok = JS_GetProperty(&mut cx, obj_root.handle(), utf8name, rval.handle_mut());
    if !ok {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return (*env).set_error(napi_generic_failure, "Failed to get property");
    }
    *result = (*env).alloc_value(rval.get());
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_has_named_property(
    env: napi_env,
    object: napi_value,
    utf8name: *const c_char,
    result: *mut bool,
) -> napi_status {
    check_args!(env, utf8name.is_null(), result.is_null());
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let obj_root = obj_val);
    let mut found = false;
    let ok = JS_HasProperty(&mut cx, obj_root.handle(), utf8name, &mut found);
    if !ok {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return (*env).set_error(napi_generic_failure, "Failed to check property");
    }
    *result = found;
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_set_element(
    env: napi_env,
    object: napi_value,
    index: u32,
    value: napi_value,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let val = unwrap_val(value).unwrap_or_else(UndefinedValue);
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let obj_root = obj_val);
    rooted!(in(raw_cx) let val_root = val);
    let ok = JS_SetElement(&mut cx, obj_root.handle(), index, val_root.handle());
    if !ok {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return (*env).set_error(napi_generic_failure, "Failed to set element");
    }
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_element(
    env: napi_env,
    object: napi_value,
    index: u32,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let obj_root = obj_val);
    rooted!(in(raw_cx) let mut rval = UndefinedValue());
    let ok = JS_GetElement(&mut cx, obj_root.handle(), index, rval.handle_mut());
    if !ok {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return (*env).set_error(napi_generic_failure, "Failed to get element");
    }
    *result = (*env).alloc_value(rval.get());
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_array_length(
    env: napi_env,
    value: napi_value,
    result: *mut u32,
) -> napi_status {
    check_args!(env, result.is_null());
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(value) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_array_expected, "Expected array"),
    };
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let obj_root = obj_val);
    let mut len = 0u32;
    if !GetArrayLength(&mut cx, obj_root.handle(), &mut len) {
        return (*env).set_error(napi_array_expected, "Failed to get array length");
    }
    *result = len;
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_throw(env: napi_env, error: napi_value) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let val = unwrap_val(error).unwrap_or_else(UndefinedValue);
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let err_root = val);
    JS_SetPendingException(
        &mut cx,
        err_root.handle(),
        jsapi::ExceptionStackBehavior::Capture,
    );
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_throw_error(
    env: napi_env,
    code: *const c_char,
    msg: *const c_char,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let err_val = make_js_error(env_ref, b"Error\0", msg, code);
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let err_root = err_val);
    JS_SetPendingException(
        &mut cx,
        err_root.handle(),
        jsapi::ExceptionStackBehavior::Capture,
    );
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_throw_type_error(
    env: napi_env,
    code: *const c_char,
    msg: *const c_char,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let err_val = make_js_error(env_ref, b"TypeError\0", msg, code);
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let err_root = err_val);
    JS_SetPendingException(
        &mut cx,
        err_root.handle(),
        jsapi::ExceptionStackBehavior::Capture,
    );
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_is_exception_pending(
    env: napi_env,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let cx = (*env).js_cx();
    *result = JS_IsExceptionPending(&cx);
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_and_clear_last_exception(
    env: napi_env,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let mut exc = UndefinedValue());
    if JS_IsExceptionPending(&cx) {
        let _ = JS_GetPendingException(&mut cx, exc.handle_mut());
        JS_ClearPendingException(&cx);
    }
    *result = (*env).alloc_value(exc.get());
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_version(env: napi_env, result: *mut u32) -> napi_status {
    check_args!(env, result.is_null());
    *result = 8;
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_last_error_info(
    env: napi_env,
    result: *mut *const napi_extended_error_info,
) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).last_error.get();
    napi_ok
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_reference(
    env: napi_env,
    value: napi_value,
    initial_refcount: u32,
    result: *mut napi_ref,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null napi_value"),
    };
    let (strong, weak, primitive_fallback) = if initial_refcount > 0 {
        (
            Some(RootedTraceableBox::from_box(Heap::boxed(val))),
            None,
            None,
        )
    } else if val.is_object() {
        let slot = env_ref.register_weak_object(val.to_object());
        (None, Some(slot), None)
    } else {
        (None, None, Some(val))
    };
    let r = Box::new(NapiRefImpl {
        refcount: initial_refcount,
        strong,
        weak,
        primitive_fallback,
    });
    *result = Box::into_raw(r);
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_delete_reference(env: napi_env, ref_ptr: napi_ref) -> napi_status {
    check_args!(env, ref_ptr.is_null());
    drop(Box::from_raw(ref_ptr));
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_reference_ref(
    env: napi_env,
    ref_ptr: napi_ref,
    result: *mut u32,
) -> napi_status {
    check_args!(env, ref_ptr.is_null());
    let r = &mut *ref_ptr;
    r.refcount = r.refcount.saturating_add(1);
    if r.refcount == 1 && r.strong.is_none() {
        if let Some(weak) = r.weak.take() {
            let ptr = (*weak.obj.get()).get();
            if !ptr.is_null() {
                r.strong = Some(RootedTraceableBox::from_box(Heap::boxed(ObjectValue(ptr))));
            }
        } else if let Some(prim) = r.primitive_fallback.take() {
            r.strong = Some(RootedTraceableBox::from_box(Heap::boxed(prim)));
        }
    }
    if !result.is_null() {
        *result = r.refcount;
    }
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_reference_unref(
    env: napi_env,
    ref_ptr: napi_ref,
    result: *mut u32,
) -> napi_status {
    check_args!(env, ref_ptr.is_null());
    let env_ref = &*env;
    let r = &mut *ref_ptr;
    if r.refcount == 0 {
        return env_ref.set_error(
            napi_generic_failure,
            "Cannot unref a reference whose refcount is already 0",
        );
    }
    r.refcount -= 1;
    if r.refcount == 0 {
        if let Some(strong) = r.strong.take() {
            let val = strong.get();
            if val.is_object() {
                r.weak = Some(env_ref.register_weak_object(val.to_object()));
            } else {
                r.primitive_fallback = Some(val);
            }
        }
    }
    if !result.is_null() {
        *result = r.refcount;
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_reference_value(
    env: napi_env,
    ref_ptr: napi_ref,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, ref_ptr.is_null(), result.is_null());
    let r = &*ref_ptr;
    let val_opt = if let Some(ref strong) = r.strong {
        Some(strong.get())
    } else if let Some(ref weak) = r.weak {
        let ptr = (*weak.obj.get()).get();
        if ptr.is_null() {
            None
        } else {
            Some(ObjectValue(ptr))
        }
    } else {
        r.primitive_fallback
    };
    *result = match val_opt {
        Some(val) => (*env).alloc_value(val),
        None => ptr::null_mut(),
    };
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_define_properties(
    env: napi_env,
    object: napi_value,
    property_count: usize,
    properties: *const napi_property_descriptor,
) -> napi_status {
    check_args!(env, property_count > 0 && properties.is_null());
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let slice = std::slice::from_raw_parts(properties, property_count);

    for desc in slice {
        let raw_cx = (*env).cx;
        let mut cx = (*env).js_cx();
        rooted!(in(raw_cx) let mut name_val = UndefinedValue());
        let name_cstr = if !desc.utf8name.is_null() {
            let cstr = CStr::from_ptr(desc.utf8name).to_owned();
            let s = cstr.to_string_lossy();
            s.as_ref().to_jsval(&mut cx, name_val.handle_mut());
            Some(cstr)
        } else if let Some(nv) = unwrap_val(desc.name) {
            if !nv.is_string() && !nv.is_symbol() {
                return (*env).set_error(napi_name_expected, "Expected property name");
            }
            name_val.set(nv);
            None
        } else {
            return (*env).set_error(napi_name_expected, "Expected property name");
        };

        rooted!(in(raw_cx) let mut id_root = jsapi::jsid::default());
        if !JS_ValueToId(&mut cx, name_val.handle(), id_root.handle_mut()) {
            return (*env).set_error(napi_name_expected, "Failed to convert property key to id");
        }

        let mut attrs: u32 = 0;
        if (desc.attributes & napi_enumerable) != 0 {
            attrs |= jsapi::JSPROP_ENUMERATE as u32;
        }
        if (desc.attributes & napi_configurable) == 0 {
            attrs |= jsapi::JSPROP_PERMANENT as u32;
        }
        if desc.getter.is_none() && desc.setter.is_none() && (desc.attributes & napi_writable) == 0
        {
            attrs |= jsapi::JSPROP_READONLY as u32;
        }

        let fn_name_ptr = name_cstr
            .as_ref()
            .map(|c| c.as_ptr())
            .unwrap_or(c"".as_ptr());

        rooted!(in(raw_cx) let obj_root = obj_val);
        let ok = if desc.getter.is_some() || desc.setter.is_some() {
            rooted!(in(raw_cx) let mut getter_obj = ptr::null_mut::<jsapi::JSObject>());
            if let Some(getter_cb) = desc.getter {
                let mut fn_val: napi_value = ptr::null_mut();
                let st = napi_create_function(
                    env,
                    fn_name_ptr,
                    NAPI_AUTO_LENGTH,
                    Some(getter_cb),
                    desc.data,
                    &mut fn_val,
                );
                if st != napi_ok {
                    return st;
                }
                if let Some(v) = unwrap_val(fn_val) {
                    if v.is_object() {
                        getter_obj.set(v.to_object());
                    }
                }
            }
            rooted!(in(raw_cx) let mut setter_obj = ptr::null_mut::<jsapi::JSObject>());
            if let Some(setter_cb) = desc.setter {
                let mut fn_val: napi_value = ptr::null_mut();
                let st = napi_create_function(
                    env,
                    fn_name_ptr,
                    NAPI_AUTO_LENGTH,
                    Some(setter_cb),
                    desc.data,
                    &mut fn_val,
                );
                if st != napi_ok {
                    return st;
                }
                if let Some(v) = unwrap_val(fn_val) {
                    if v.is_object() {
                        setter_obj.set(v.to_object());
                    }
                }
            }
            jsapi::JS_DefinePropertyById4(
                raw_cx,
                obj_root.handle().into(),
                id_root.handle().into(),
                getter_obj.handle().into(),
                setter_obj.handle().into(),
                attrs,
            )
        } else {
            let prop_val = if desc.method.is_some() {
                let mut fn_val: napi_value = ptr::null_mut();
                let st = napi_create_function(
                    env,
                    fn_name_ptr,
                    NAPI_AUTO_LENGTH,
                    desc.method,
                    desc.data,
                    &mut fn_val,
                );
                if st != napi_ok {
                    return st;
                }
                unwrap_val(fn_val).unwrap_or_else(UndefinedValue)
            } else if !desc.value.is_null() {
                unwrap_val(desc.value).unwrap_or_else(UndefinedValue)
            } else {
                UndefinedValue()
            };
            rooted!(in(raw_cx) let val_root = prop_val);
            jsapi::JS_DefinePropertyById2(
                raw_cx,
                obj_root.handle().into(),
                id_root.handle().into(),
                val_root.handle().into(),
                attrs,
            )
        };

        if !ok {
            if JS_IsExceptionPending(&cx) {
                return (*env).set_error(napi_pending_exception, "Failed to define property");
            }
            return (*env).set_error(napi_generic_failure, "Failed to define property");
        }
    }
    (*env).clear_error()
}

// ============================================================================
// Call & Coercion
// ============================================================================

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_call_function(
    env: napi_env,
    recv: napi_value,
    func: napi_value,
    argc: usize,
    argv: *const napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, func.is_null(), argc > 0 && argv.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let recv_val = unwrap_val(recv).unwrap_or_else(UndefinedValue);
    let func_val = match unwrap_val(func) {
        Some(v) if v.is_object() && JS_ObjectIsFunction(v.to_object()) => v,
        _ => return env_ref.set_error(napi_function_expected, "Expected function"),
    };

    let mut args_vec = Vec::with_capacity(argc);
    if argc > 0 {
        let slice = std::slice::from_raw_parts(argv, argc);
        for &arg in slice {
            args_vec.push(unwrap_val(arg).unwrap_or_else(UndefinedValue));
        }
    }

    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let recv_root = recv_val);
    rooted!(in(raw_cx) let func_root = func_val);
    rooted!(in(raw_cx) let mut rval = UndefinedValue());

    let args = jsapi::HandleValueArray {
        length_: args_vec.len(),
        elements_: if args_vec.is_empty() {
            ptr::null_mut()
        } else {
            args_vec.as_ptr() as *mut JSVal
        },
    };

    let ok = Call(
        &mut cx,
        recv_root.handle(),
        func_root.handle(),
        &args,
        rval.handle_mut(),
    );
    if !ok {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Function call failed");
    }
    if !result.is_null() {
        *result = env_ref.alloc_value(rval.get());
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_new_instance(
    env: napi_env,
    constructor: napi_value,
    argc: usize,
    argv: *const napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(
        env,
        constructor.is_null(),
        result.is_null(),
        argc > 0 && argv.is_null()
    );
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let ctor_val = match unwrap_val(constructor) {
        Some(v) if v.is_object() => v,
        _ => return env_ref.set_error(napi_function_expected, "Expected constructor"),
    };

    let mut args_vec = Vec::with_capacity(argc);
    if argc > 0 {
        let slice = std::slice::from_raw_parts(argv, argc);
        for &arg in slice {
            args_vec.push(unwrap_val(arg).unwrap_or_else(UndefinedValue));
        }
    }

    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let ctor_root = ctor_val);
    rooted!(in(raw_cx) let new_target = ctor_val.to_object());
    rooted!(in(raw_cx) let mut obj_rval = ptr::null_mut::<jsapi::JSObject>());

    let args = jsapi::HandleValueArray {
        length_: args_vec.len(),
        elements_: if args_vec.is_empty() {
            ptr::null_mut()
        } else {
            args_vec.as_ptr() as *mut JSVal
        },
    };

    let ok = Construct(
        &mut cx,
        ctor_root.handle(),
        new_target.handle(),
        &args,
        obj_rval.handle_mut(),
    );
    if !ok || obj_rval.get().is_null() {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Constructor call failed");
    }
    *result = env_ref.alloc_value(ObjectValue(obj_rval.get()));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_new_target(
    env: napi_env,
    cbinfo: napi_callback_info,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, cbinfo.is_null(), result.is_null());
    *result = (*cbinfo).new_target;
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_coerce_to_bool(
    env: napi_env,
    value: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null napi_value"),
    };
    let raw_cx = env_ref.cx;
    rooted!(in(raw_cx) let val_root = val);
    let b = jsapi::ToBooleanSlow(val_root.handle().into());
    *result = env_ref.alloc_value(BooleanValue(b));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_coerce_to_number(
    env: napi_env,
    value: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null napi_value"),
    };
    let raw_cx = env_ref.cx;
    let cx = env_ref.js_cx();
    rooted!(in(raw_cx) let val_root = val);
    let mut num = 0.0f64;
    if !jsapi::ToNumberSlow(raw_cx, val_root.handle().into(), &mut num) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to coerce to number");
    }
    *result = env_ref.alloc_value(DoubleValue(num));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_coerce_to_object(
    env: napi_env,
    value: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null napi_value"),
    };
    let raw_cx = env_ref.cx;
    let cx = env_ref.js_cx();
    rooted!(in(raw_cx) let val_root = val);
    let obj = jsapi::ToObjectSlow(raw_cx, val_root.handle().into(), false);
    if obj.is_null() {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to coerce to object");
    }
    *result = env_ref.alloc_value(ObjectValue(obj));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_coerce_to_string(
    env: napi_env,
    value: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null napi_value"),
    };
    let raw_cx = env_ref.cx;
    let cx = env_ref.js_cx();
    rooted!(in(raw_cx) let val_root = val);
    let s = jsapi::ToStringSlow(raw_cx, val_root.handle().into());
    if s.is_null() {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to coerce to string");
    }
    *result = env_ref.alloc_value(mozjs::jsval::StringValue(&*s));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_strict_equals(
    env: napi_env,
    lhs: napi_value,
    rhs: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let lval = match unwrap_val(lhs) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null lhs"),
    };
    let rval = match unwrap_val(rhs) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null rhs"),
    };
    let raw_cx = env_ref.cx;
    let cx = env_ref.js_cx();
    rooted!(in(raw_cx) let lhs_root = lval);
    rooted!(in(raw_cx) let rhs_root = rval);
    let mut eq = false;
    if !StrictlyEqual(&cx, lhs_root.handle(), rhs_root.handle(), &mut eq) {
        return env_ref.set_error(napi_generic_failure, "Strict equals failed");
    }
    *result = eq;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_instanceof(
    env: napi_env,
    object: napi_value,
    constructor: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null object"),
    };
    let ctor_obj = match unwrap_val(constructor) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_function_expected, "Expected constructor"),
    };
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let ctor_root = ctor_obj);
    rooted!(in(raw_cx) let obj_root = obj_val);
    let mut is_inst = false;
    if !JS_HasInstance(&mut cx, ctor_root.handle(), obj_root.handle(), &mut is_inst) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "instanceof failed");
    }
    *result = is_inst;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_is_array(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null napi_value"),
    };
    if !val.is_object() {
        *result = false;
        return env_ref.clear_error();
    }
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let obj_root = val.to_object());
    let mut is_arr = false;
    if !IsArray(&mut cx, obj_root.handle(), &mut is_arr) {
        return env_ref.set_error(napi_generic_failure, "is_array check failed");
    }
    *result = is_arr;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_property_names(
    env: napi_env,
    object: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let obj_ptr = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let obj_root = obj_ptr);
    let mut ids = IdVector::new(&mut cx);
    // Enumerable non-symbol own + prototype property names (matching Node's napi_get_property_names)
    // without touching user-mutable globalThis.Object.keys.
    if !GetPropertyKeys(&mut cx, obj_root.handle(), 0, ids.handle_mut()) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to enumerate properties");
    }
    let len = ids.len();
    let arr = NewArrayObject1(&mut cx, len);
    if arr.is_null() {
        return env_ref.set_error(
            napi_generic_failure,
            "Failed to allocate property names array",
        );
    }
    rooted!(in(raw_cx) let arr_root = arr);
    for idx in 0..len {
        let raw_id = ids[idx];
        rooted!(in(raw_cx) let mut key_val = UndefinedValue());
        if !JS_IdToValue(&cx, raw_id, key_val.handle_mut()) {
            if JS_IsExceptionPending(&cx) {
                return (*env).set_error(napi_pending_exception, "Exception is pending");
            }
            return env_ref.set_error(napi_generic_failure, "Failed to convert property key");
        }
        if !key_val.get().is_string() {
            let s = jsapi::ToStringSlow(raw_cx, key_val.handle().into());
            if s.is_null() {
                if JS_IsExceptionPending(&cx) {
                    return (*env).set_error(napi_pending_exception, "Exception is pending");
                }
                return env_ref.set_error(napi_generic_failure, "Failed to stringify property key");
            }
            key_val.set(mozjs::jsval::StringValue(&*s));
        }
        if !JS_SetElement(&mut cx, arr_root.handle(), idx as u32, key_val.handle()) {
            if JS_IsExceptionPending(&cx) {
                return (*env).set_error(napi_pending_exception, "Exception is pending");
            }
            return env_ref.set_error(
                napi_generic_failure,
                "Failed to populate property names array",
            );
        }
    }
    *result = env_ref.alloc_value(ObjectValue(arr_root.get()));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_set_property(
    env: napi_env,
    object: napi_value,
    key: napi_value,
    value: napi_value,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let obj = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let key_val = match unwrap_val(key) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null key"),
    };
    let val = unwrap_val(value).unwrap_or_else(UndefinedValue);
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let obj_root = obj);
    rooted!(in(raw_cx) let key_root = key_val);
    rooted!(in(raw_cx) let val_root = val);
    rooted!(in(raw_cx) let mut id = jsapi::PropertyKey { asBits_: 0 });
    if !JS_ValueToId(&mut cx, key_root.handle(), id.handle_mut()) {
        return env_ref.set_error(napi_generic_failure, "Failed to convert key to property id");
    }
    if !JS_SetPropertyById(&mut cx, obj_root.handle(), id.handle(), val_root.handle()) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to set property");
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_property(
    env: napi_env,
    object: napi_value,
    key: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let obj = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let key_val = match unwrap_val(key) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null key"),
    };
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let obj_root = obj);
    rooted!(in(raw_cx) let key_root = key_val);
    rooted!(in(raw_cx) let mut id = jsapi::PropertyKey { asBits_: 0 });
    if !JS_ValueToId(&mut cx, key_root.handle(), id.handle_mut()) {
        return env_ref.set_error(napi_generic_failure, "Failed to convert key to property id");
    }
    rooted!(in(raw_cx) let mut rval = UndefinedValue());
    if !JS_GetPropertyById(&mut cx, obj_root.handle(), id.handle(), rval.handle_mut()) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to get property");
    }
    *result = env_ref.alloc_value(rval.get());
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_has_property(
    env: napi_env,
    object: napi_value,
    key: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let obj = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let key_val = match unwrap_val(key) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null key"),
    };
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let obj_root = obj);
    rooted!(in(raw_cx) let key_root = key_val);
    rooted!(in(raw_cx) let mut id = jsapi::PropertyKey { asBits_: 0 });
    if !JS_ValueToId(&mut cx, key_root.handle(), id.handle_mut()) {
        return env_ref.set_error(napi_generic_failure, "Failed to convert key to property id");
    }
    let mut found = false;
    if !JS_HasPropertyById(&mut cx, obj_root.handle(), id.handle(), &mut found) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to check property");
    }
    *result = found;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_delete_property(
    env: napi_env,
    object: napi_value,
    key: napi_value,
    result: *mut bool,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let obj = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let key_val = match unwrap_val(key) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null key"),
    };
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let obj_root = obj);
    rooted!(in(raw_cx) let key_root = key_val);
    rooted!(in(raw_cx) let mut id = jsapi::PropertyKey { asBits_: 0 });
    if !JS_ValueToId(&mut cx, key_root.handle(), id.handle_mut()) {
        return env_ref.set_error(napi_generic_failure, "Failed to convert key to property id");
    }
    let mut deleted = jsapi::ObjectOpResult { code_: 0 };
    if !JS_DeletePropertyById(&mut cx, obj_root.handle(), id.handle(), &mut deleted) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to delete property");
    }
    if !result.is_null() {
        *result = deleted.code_ == 0;
    }
    env_ref.clear_error()
}

// ============================================================================
// Buffer / ArrayBuffer / TypedArray
// ============================================================================

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_is_buffer(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => {
            *result = false;
            return env_ref.clear_error();
        }
    };
    if !val.is_object() {
        *result = false;
        return env_ref.clear_error();
    }
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    let obj = val.to_object();
    rooted!(in(raw_cx) let obj_root = obj);
    rooted!(in(raw_cx) let mut is_buf_prop = UndefinedValue());
    let has_flag = JS_GetProperty(
        &mut cx,
        obj_root.handle(),
        c"_isBuffer".as_ptr(),
        is_buf_prop.handle_mut(),
    ) && is_buf_prop.get().is_boolean()
        && is_buf_prop.get().to_boolean();
    *result = has_flag
        || (jsapi::JS_IsTypedArrayObject(obj)
            && jsapi::JS_GetArrayBufferViewType(obj) == jsapi::JS::Scalar::Type::Uint8);
    env_ref.clear_error()
}

/// # Safety
/// Must be called on the active JS thread while `env_ref.cx` is inside a valid realm.
unsafe fn create_buffer_object(
    env_ref: &NapiEnvImpl,
    length: usize,
) -> Result<*mut jsapi::JSObject, napi_status> {
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    // Create an ArrayBuffer so the backing store is out-of-line (stable pointer) when length > 0,
    // then wrap it in globalThis.Buffer if available (else Uint8Array).
    let ab = jsapi::NewArrayBuffer(raw_cx, length);
    if ab.is_null() {
        return Err(env_ref.set_error(napi_generic_failure, "Failed to allocate ArrayBuffer"));
    }
    rooted!(in(raw_cx) let ab_val = ObjectValue(ab));
    rooted!(in(raw_cx) let global = CurrentGlobalOrNull(&cx));
    rooted!(in(raw_cx) let mut buf_ctor = UndefinedValue());
    if !global.get().is_null()
        && JS_GetProperty(
            &mut cx,
            global.handle(),
            c"Buffer".as_ptr(),
            buf_ctor.handle_mut(),
        )
        && buf_ctor.get().is_object()
    {
        rooted!(in(raw_cx) let ctor_obj = buf_ctor.get().to_object());
        rooted!(in(raw_cx) let mut from_fn = UndefinedValue());
        if JS_GetProperty(
            &mut cx,
            ctor_obj.handle(),
            c"from".as_ptr(),
            from_fn.handle_mut(),
        ) && from_fn.get().is_object()
        {
            let args_arr = [ab_val.get()];
            let args = jsapi::HandleValueArray {
                length_: 1,
                elements_: args_arr.as_ptr() as *mut JSVal,
            };
            rooted!(in(raw_cx) let mut rval = UndefinedValue());
            if Call(
                &mut cx,
                buf_ctor.handle(),
                from_fn.handle(),
                &args,
                rval.handle_mut(),
            ) && rval.get().is_object()
            {
                return Ok(rval.get().to_object());
            }
        }
    }
    rooted!(in(raw_cx) let ab_root = ab);
    let ta = jsapi::JS_NewUint8ArrayWithBuffer(raw_cx, ab_root.handle().into(), 0, length as i64);
    if ta.is_null() {
        return Err(env_ref.set_error(napi_generic_failure, "Failed to create Uint8Array"));
    }
    Ok(ta)
}

/// # Safety
/// `view_obj` must be a non-null ArrayBufferView object owned by `env_ref.cx`.
unsafe fn get_out_of_line_view_data(
    env_ref: &NapiEnvImpl,
    view_obj: *mut jsapi::JSObject,
) -> Result<(usize, *mut c_void), napi_status> {
    if !jsapi::JS::EnsureNonInlineArrayBufferOrView(env_ref.cx, view_obj) {
        return Err(env_ref.set_error(
            napi_generic_failure,
            "Failed to move ArrayBufferView backing storage out-of-line",
        ));
    }
    let mut byte_len = 0usize;
    let mut is_shared = false;
    let mut data_ptr: *mut u8 = ptr::null_mut();
    jsapi::js::GetArrayBufferViewLengthAndData(
        view_obj,
        &mut byte_len,
        &mut is_shared,
        &mut data_ptr,
    );
    Ok((byte_len, data_ptr as *mut c_void))
}

/// # Safety
/// `ab_obj` must be a non-null ArrayBuffer object owned by `env_ref.cx`.
unsafe fn get_out_of_line_arraybuffer_data(
    env_ref: &NapiEnvImpl,
    ab_obj: *mut jsapi::JSObject,
) -> Result<(usize, *mut c_void), napi_status> {
    if !jsapi::JS::EnsureNonInlineArrayBufferOrView(env_ref.cx, ab_obj) {
        return Err(env_ref.set_error(
            napi_generic_failure,
            "Failed to move ArrayBuffer backing storage out-of-line",
        ));
    }
    let mut byte_len = 0usize;
    let mut is_shared = false;
    let mut data_ptr: *mut u8 = ptr::null_mut();
    jsapi::JS::GetArrayBufferLengthAndData(ab_obj, &mut byte_len, &mut is_shared, &mut data_ptr);
    Ok((byte_len, data_ptr as *mut c_void))
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_buffer(
    env: napi_env,
    length: usize,
    data: *mut *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let buf_obj = match create_buffer_object(env_ref, length) {
        Ok(o) => o,
        Err(st) => return st,
    };
    if !data.is_null() {
        match get_out_of_line_view_data(env_ref, buf_obj) {
            Ok((_, ptr)) => *data = ptr,
            Err(st) => return st,
        }
    }
    *result = env_ref.alloc_value(ObjectValue(buf_obj));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_buffer_copy(
    env: napi_env,
    length: usize,
    data: *const c_void,
    result_data: *mut *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null(), length > 0 && data.is_null());
    let env_ref = &*env;
    let buf_obj = match create_buffer_object(env_ref, length) {
        Ok(o) => o,
        Err(st) => return st,
    };
    let (_, dst) = match get_out_of_line_view_data(env_ref, buf_obj) {
        Ok(pair) => pair,
        Err(st) => return st,
    };
    if length > 0 && !dst.is_null() {
        ptr::copy_nonoverlapping(data as *const u8, dst as *mut u8, length);
    }
    if !result_data.is_null() {
        *result_data = dst;
    }
    *result = env_ref.alloc_value(ObjectValue(buf_obj));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_buffer_info(
    env: napi_env,
    value: napi_value,
    data: *mut *mut c_void,
    length: *mut usize,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let obj = match unwrap_val(value) {
        Some(v) if v.is_object() && jsapi::JS_IsArrayBufferViewObject(v.to_object()) => {
            v.to_object()
        }
        _ => return env_ref.set_error(napi_object_expected, "Expected Buffer/TypedArray"),
    };
    if !data.is_null() {
        match get_out_of_line_view_data(env_ref, obj) {
            Ok((byte_len, ptr)) => {
                *data = ptr;
                if !length.is_null() {
                    *length = byte_len;
                }
            }
            Err(st) => return st,
        }
    } else if !length.is_null() {
        *length = jsapi::JS_GetArrayBufferViewByteLength(obj);
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_is_arraybuffer(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let is_ab = match unwrap_val(value) {
        Some(v) if v.is_object() => jsapi::IsArrayBufferObject(v.to_object()),
        _ => false,
    };
    *result = is_ab;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_arraybuffer(
    env: napi_env,
    byte_length: usize,
    data: *mut *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let ab = jsapi::NewArrayBuffer(env_ref.cx, byte_length);
    if ab.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create ArrayBuffer");
    }
    if !data.is_null() {
        match get_out_of_line_arraybuffer_data(env_ref, ab) {
            Ok((_, ptr)) => *data = ptr,
            Err(st) => return st,
        }
    }
    *result = env_ref.alloc_value(ObjectValue(ab));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_arraybuffer_info(
    env: napi_env,
    arraybuffer: napi_value,
    data: *mut *mut c_void,
    byte_length: *mut usize,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let ab = match unwrap_val(arraybuffer) {
        Some(v) if v.is_object() && jsapi::IsArrayBufferObject(v.to_object()) => v.to_object(),
        _ => return env_ref.set_error(napi_invalid_arg, "Expected ArrayBuffer"),
    };
    if !data.is_null() {
        match get_out_of_line_arraybuffer_data(env_ref, ab) {
            Ok((len, ptr)) => {
                *data = ptr;
                if !byte_length.is_null() {
                    *byte_length = len;
                }
            }
            Err(st) => return st,
        }
    } else if !byte_length.is_null() {
        *byte_length = jsapi::GetArrayBufferByteLength(ab);
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_is_typedarray(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let is_ta = match unwrap_val(value) {
        Some(v) if v.is_object() => jsapi::JS_IsTypedArrayObject(v.to_object()),
        _ => false,
    };
    *result = is_ta;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_typedarray(
    env: napi_env,
    type_: napi_typedarray_type,
    length: usize,
    arraybuffer: napi_value,
    byte_offset: usize,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let ab = match unwrap_val(arraybuffer) {
        Some(v) if v.is_object() && jsapi::IsArrayBufferObject(v.to_object()) => v.to_object(),
        _ => return env_ref.set_error(napi_invalid_arg, "Expected ArrayBuffer"),
    };
    let raw_cx = env_ref.cx;
    rooted!(in(raw_cx) let ab_root = ab);
    let len_i64 = length as i64;
    let ta = match type_ {
        napi_int8_array => {
            jsapi::JS_NewInt8ArrayWithBuffer(raw_cx, ab_root.handle().into(), byte_offset, len_i64)
        }
        napi_uint8_array => {
            jsapi::JS_NewUint8ArrayWithBuffer(raw_cx, ab_root.handle().into(), byte_offset, len_i64)
        }
        napi_uint8_clamped_array => jsapi::JS_NewUint8ClampedArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        napi_int16_array => {
            jsapi::JS_NewInt16ArrayWithBuffer(raw_cx, ab_root.handle().into(), byte_offset, len_i64)
        }
        napi_uint16_array => jsapi::JS_NewUint16ArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        napi_int32_array => {
            jsapi::JS_NewInt32ArrayWithBuffer(raw_cx, ab_root.handle().into(), byte_offset, len_i64)
        }
        napi_uint32_array => jsapi::JS_NewUint32ArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        napi_float32_array => jsapi::JS_NewFloat32ArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        napi_float64_array => jsapi::JS_NewFloat64ArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        napi_bigint64_array => jsapi::JS_NewBigInt64ArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        napi_biguint64_array => jsapi::JS_NewBigUint64ArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        _ => return env_ref.set_error(napi_invalid_arg, "Invalid typedarray type"),
    };
    if ta.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create TypedArray");
    }
    *result = env_ref.alloc_value(ObjectValue(ta));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_typedarray_info(
    env: napi_env,
    typedarray: napi_value,
    type_: *mut napi_typedarray_type,
    length: *mut usize,
    data: *mut *mut c_void,
    arraybuffer: *mut napi_value,
    byte_offset: *mut usize,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let ta = match unwrap_val(typedarray) {
        Some(v) if v.is_object() && jsapi::JS_IsTypedArrayObject(v.to_object()) => v.to_object(),
        _ => return env_ref.set_error(napi_invalid_arg, "Expected TypedArray"),
    };
    if !type_.is_null() {
        let sm_type = jsapi::JS_GetArrayBufferViewType(ta);
        *type_ = match sm_type {
            jsapi::JS::Scalar::Type::Int8 => napi_int8_array,
            jsapi::JS::Scalar::Type::Uint8 => napi_uint8_array,
            jsapi::JS::Scalar::Type::Uint8Clamped => napi_uint8_clamped_array,
            jsapi::JS::Scalar::Type::Int16 => napi_int16_array,
            jsapi::JS::Scalar::Type::Uint16 => napi_uint16_array,
            jsapi::JS::Scalar::Type::Int32 => napi_int32_array,
            jsapi::JS::Scalar::Type::Uint32 => napi_uint32_array,
            jsapi::JS::Scalar::Type::Float32 => napi_float32_array,
            jsapi::JS::Scalar::Type::Float64 => napi_float64_array,
            jsapi::JS::Scalar::Type::BigInt64 => napi_bigint64_array,
            jsapi::JS::Scalar::Type::BigUint64 => napi_biguint64_array,
            _ => napi_uint8_array,
        };
    }
    if !length.is_null() {
        *length = jsapi::JS_GetTypedArrayLength(ta);
    }
    if !byte_offset.is_null() {
        *byte_offset = jsapi::JS_GetArrayBufferViewByteOffset(ta);
    }
    if !data.is_null() {
        match get_out_of_line_view_data(env_ref, ta) {
            Ok((_, ptr)) => *data = ptr,
            Err(st) => return st,
        }
    }
    if !arraybuffer.is_null() {
        let raw_cx = env_ref.cx;
        rooted!(in(raw_cx) let ta_root = ta);
        let mut is_shared = false;
        let ab =
            jsapi::JS_GetArrayBufferViewBuffer(raw_cx, ta_root.handle().into(), &mut is_shared);
        if ab.is_null() {
            return env_ref.set_error(napi_generic_failure, "Failed to get ArrayBuffer");
        }
        *arraybuffer = env_ref.alloc_value(ObjectValue(ab));
    }
    env_ref.clear_error()
}

// ============================================================================
// Promise & Async Work
// ============================================================================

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
    async_registry()
        .lock()
        .unwrap()
        .completed
        .push_back((state, cx_id));
    (*env).clear_error()
}

// ============================================================================
// Threadsafe Functions
// ============================================================================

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
        drop(Arc::from_raw(func));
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

// ============================================================================
// Class & Wrap
// ============================================================================

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_define_class(
    env: napi_env,
    utf8name: *const c_char,
    length: usize,
    constructor: napi_callback,
    data: *mut c_void,
    property_count: usize,
    properties: *const napi_property_descriptor,
    result: *mut napi_value,
) -> napi_status {
    check_args!(
        env,
        constructor.is_none(),
        result.is_null(),
        property_count > 0 && properties.is_null()
    );
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let name_cstr = if utf8name.is_null() {
        CString::new("").unwrap()
    } else if length == NAPI_AUTO_LENGTH {
        CStr::from_ptr(utf8name).to_owned()
    } else {
        let bytes = std::slice::from_raw_parts(utf8name as *const u8, length);
        CString::new(bytes).unwrap_or_else(|_| CString::new("").unwrap())
    };

    let cb_id = env_ref.register_callback(NapiCallbackEntry {
        env,
        cb: constructor.unwrap(),
        data,
    });

    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    let fun = NewFunctionWithReserved(
        &mut cx,
        Some(napi_js_trampoline),
        0,
        jsapi::JSFUN_CONSTRUCTOR,
        name_cstr.as_ptr(),
    );
    if fun.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create constructor");
    }
    rooted!(in(raw_cx) let fun_obj = JS_GetFunctionObject(fun));
    if fun_obj.get().is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to get constructor object");
    }
    rooted!(in(raw_cx) let id_val = DoubleValue(cb_id as f64));
    jsapi::js::SetFunctionNativeReserved(fun_obj.get(), 0, &id_val.get());

    rooted!(in(raw_cx) let mut proto_val = UndefinedValue());
    if !JS_GetProperty(
        &mut cx,
        fun_obj.handle(),
        c"prototype".as_ptr(),
        proto_val.handle_mut(),
    ) {
        return env_ref.set_error(napi_generic_failure, "Failed to get constructor prototype");
    }
    let proto_obj = if proto_val.get().is_object() {
        proto_val.get().to_object()
    } else {
        let p = JS_NewPlainObject(&mut cx);
        if p.is_null() {
            return env_ref.set_error(napi_generic_failure, "Failed to allocate class prototype");
        }
        rooted!(in(raw_cx) let p_val = ObjectValue(p));
        if !JS_SetProperty(
            &mut cx,
            fun_obj.handle(),
            c"prototype".as_ptr(),
            p_val.handle(),
        ) {
            return env_ref.set_error(napi_generic_failure, "Failed to set class prototype");
        }
        p
    };

    let ctor_napi = env_ref.alloc_value(ObjectValue(fun_obj.get()));
    let proto_napi = env_ref.alloc_value(ObjectValue(proto_obj));

    if property_count > 0 {
        let slice = std::slice::from_raw_parts(properties, property_count);
        for desc in slice {
            let target = if (desc.attributes & napi_static) != 0 {
                ctor_napi
            } else {
                proto_napi
            };
            let st =
                napi_define_properties(env, target, 1, desc as *const napi_property_descriptor);
            if st != napi_ok {
                return st;
            }
        }
    }

    *result = ctor_napi;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_wrap(
    env: napi_env,
    js_object: napi_value,
    native_object: *mut c_void,
    finalize_cb: napi_finalize,
    finalize_hint: *mut c_void,
    result: *mut napi_ref,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let obj = match unwrap_val(js_object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    match env_ref.get_wrap_id(obj) {
        Ok(Some(_)) => return env_ref.set_error(napi_invalid_arg, "Object is already wrapped"),
        Ok(None) => {}
        Err(st) => return st,
    }
    let wrap_id = env_ref.next_wrap_id.get();
    env_ref.next_wrap_id.set(wrap_id.wrapping_add(1));
    let record = Rc::new(NapiWrapRecord {
        wrap_id,
        native_object,
        finalize_cb,
        finalize_hint,
        env_ptr: env,
        env_alive: Rc::clone(&env_ref.env_alive),
        finalized: Cell::new(false),
    });
    if let Err(st) = env_ref.set_wrap_record(obj, Some(Rc::clone(&record))) {
        return st;
    }
    env_ref.wraps.borrow_mut().insert(wrap_id, record);
    if !result.is_null() {
        let st = napi_create_reference(env, js_object, 0, result);
        if st != napi_ok {
            return st;
        }
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_unwrap(
    env: napi_env,
    js_object: napi_value,
    result: *mut *mut c_void,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let obj = match unwrap_val(js_object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let wrap_id = match env_ref.get_wrap_id(obj) {
        Ok(Some(id)) => id,
        Ok(None) => {
            return env_ref.set_error(napi_invalid_arg, "Object has no wrapped native pointer")
        }
        Err(st) => return st,
    };
    let found = env_ref
        .wraps
        .borrow()
        .get(&wrap_id)
        .filter(|entry| !entry.finalized.get())
        .map(|entry| entry.native_object);
    match found {
        Some(ptr) => {
            *result = ptr;
            env_ref.clear_error()
        }
        None => env_ref.set_error(napi_invalid_arg, "Wrapped native pointer not found"),
    }
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_remove_wrap(
    env: napi_env,
    js_object: napi_value,
    result: *mut *mut c_void,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let obj = match unwrap_val(js_object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let wrap_id = match env_ref.get_wrap_id(obj) {
        Ok(Some(id)) => id,
        Ok(None) => {
            return env_ref.set_error(napi_invalid_arg, "Object has no wrapped native pointer")
        }
        Err(st) => return st,
    };
    let entry = env_ref.wraps.borrow_mut().remove(&wrap_id);
    if let Err(st) = env_ref.set_wrap_record(obj, None) {
        return st;
    }
    match entry {
        Some(e) => {
            e.finalized.set(true);
            if !result.is_null() {
                *result = e.native_object;
            }
            env_ref.clear_error()
        }
        None => env_ref.set_error(napi_invalid_arg, "Wrapped native pointer not found"),
    }
}

#[derive(Copy, Clone)]
struct SyncPtr(#[allow(dead_code)] *const ());
// SAFETY: `NAPI_EXPORT_KEEPALIVE` only stores immutable function code pointers in static storage.
unsafe impl Sync for SyncPtr {}

/// Keeps all N-API symbols referenced so the linker preserves them in `.dynsym`
/// when `-Wl,--export-dynamic` is enabled.
#[used]
static NAPI_EXPORT_KEEPALIVE: [SyncPtr; 90] = [
    SyncPtr(napi_module_register as *const ()),
    SyncPtr(napi_get_version as *const ()),
    SyncPtr(napi_open_handle_scope as *const ()),
    SyncPtr(napi_close_handle_scope as *const ()),
    SyncPtr(napi_open_escapable_handle_scope as *const ()),
    SyncPtr(napi_close_escapable_handle_scope as *const ()),
    SyncPtr(napi_escape_handle as *const ()),
    SyncPtr(napi_get_undefined as *const ()),
    SyncPtr(napi_get_null as *const ()),
    SyncPtr(napi_get_boolean as *const ()),
    SyncPtr(napi_get_global as *const ()),
    SyncPtr(napi_create_int32 as *const ()),
    SyncPtr(napi_create_uint32 as *const ()),
    SyncPtr(napi_create_int64 as *const ()),
    SyncPtr(napi_create_double as *const ()),
    SyncPtr(napi_create_string_utf8 as *const ()),
    SyncPtr(napi_create_object as *const ()),
    SyncPtr(napi_create_array as *const ()),
    SyncPtr(napi_create_array_with_length as *const ()),
    SyncPtr(napi_create_function as *const ()),
    SyncPtr(napi_create_error as *const ()),
    SyncPtr(napi_create_type_error as *const ()),
    SyncPtr(napi_typeof as *const ()),
    SyncPtr(napi_get_value_int32 as *const ()),
    SyncPtr(napi_get_value_uint32 as *const ()),
    SyncPtr(napi_get_value_int64 as *const ()),
    SyncPtr(napi_get_value_double as *const ()),
    SyncPtr(napi_get_value_bool as *const ()),
    SyncPtr(napi_get_value_string_utf8 as *const ()),
    SyncPtr(napi_get_cb_info as *const ()),
    SyncPtr(napi_set_named_property as *const ()),
    SyncPtr(napi_get_named_property as *const ()),
    SyncPtr(napi_has_named_property as *const ()),
    SyncPtr(napi_set_element as *const ()),
    SyncPtr(napi_get_element as *const ()),
    SyncPtr(napi_get_array_length as *const ()),
    SyncPtr(napi_throw as *const ()),
    SyncPtr(napi_throw_error as *const ()),
    SyncPtr(napi_throw_type_error as *const ()),
    SyncPtr(napi_is_exception_pending as *const ()),
    SyncPtr(napi_get_and_clear_last_exception as *const ()),
    SyncPtr(napi_get_last_error_info as *const ()),
    SyncPtr(napi_create_reference as *const ()),
    SyncPtr(napi_delete_reference as *const ()),
    SyncPtr(napi_reference_ref as *const ()),
    SyncPtr(napi_reference_unref as *const ()),
    SyncPtr(napi_get_reference_value as *const ()),
    SyncPtr(napi_define_properties as *const ()),
    SyncPtr(napi_call_function as *const ()),
    SyncPtr(napi_new_instance as *const ()),
    SyncPtr(napi_get_new_target as *const ()),
    SyncPtr(napi_coerce_to_bool as *const ()),
    SyncPtr(napi_coerce_to_number as *const ()),
    SyncPtr(napi_coerce_to_object as *const ()),
    SyncPtr(napi_coerce_to_string as *const ()),
    SyncPtr(napi_strict_equals as *const ()),
    SyncPtr(napi_instanceof as *const ()),
    SyncPtr(napi_is_array as *const ()),
    SyncPtr(napi_get_property_names as *const ()),
    SyncPtr(napi_set_property as *const ()),
    SyncPtr(napi_get_property as *const ()),
    SyncPtr(napi_has_property as *const ()),
    SyncPtr(napi_delete_property as *const ()),
    SyncPtr(napi_is_buffer as *const ()),
    SyncPtr(napi_create_buffer as *const ()),
    SyncPtr(napi_create_buffer_copy as *const ()),
    SyncPtr(napi_get_buffer_info as *const ()),
    SyncPtr(napi_is_arraybuffer as *const ()),
    SyncPtr(napi_create_arraybuffer as *const ()),
    SyncPtr(napi_get_arraybuffer_info as *const ()),
    SyncPtr(napi_is_typedarray as *const ()),
    SyncPtr(napi_create_typedarray as *const ()),
    SyncPtr(napi_get_typedarray_info as *const ()),
    SyncPtr(napi_create_promise as *const ()),
    SyncPtr(napi_resolve_deferred as *const ()),
    SyncPtr(napi_reject_deferred as *const ()),
    SyncPtr(napi_create_async_work as *const ()),
    SyncPtr(napi_delete_async_work as *const ()),
    SyncPtr(napi_queue_async_work as *const ()),
    SyncPtr(napi_cancel_async_work as *const ()),
    SyncPtr(napi_create_threadsafe_function as *const ()),
    SyncPtr(napi_call_threadsafe_function as *const ()),
    SyncPtr(napi_release_threadsafe_function as *const ()),
    SyncPtr(napi_acquire_threadsafe_function as *const ()),
    SyncPtr(napi_ref_threadsafe_function as *const ()),
    SyncPtr(napi_unref_threadsafe_function as *const ()),
    SyncPtr(napi_define_class as *const ()),
    SyncPtr(napi_wrap as *const ()),
    SyncPtr(napi_unwrap as *const ()),
    SyncPtr(napi_remove_wrap as *const ()),
];

#[cfg(test)]
mod tests {
    use super::*;
    use mozjs::jsapi::{JS_NewGlobalObject, OnNewGlobalHookOption};
    use mozjs::realm::AutoRealm;
    use mozjs::rust::{
        evaluate_script, CompileOptionsWrapper, RealmOptions, Runtime as MozRuntime,
        SIMPLE_GLOBAL_CLASS,
    };

    unsafe extern "C" fn test_cb_return_magic(
        env: napi_env,
        info: napi_callback_info,
    ) -> napi_value {
        let mut data: *mut c_void = ptr::null_mut();
        let _ = napi_get_cb_info(
            env,
            info,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut data,
        );
        let mut out: napi_value = ptr::null_mut();
        let magic = data as usize as i32;
        let _ = napi_create_int32(env, magic, &mut out);
        out
    }

    fn run_with_napi_env<F>(f: F)
    where
        F: FnOnce(napi_env, &mut JSContext, HandleObject),
    {
        let engine = crate::get_shared_engine().expect("engine init");
        let mut moz_rt = MozRuntime::new(engine.0.handle());
        let cx = moz_rt.cx();
        let raw_cx = unsafe { cx.raw_cx() };
        unsafe {
            let realm_options = RealmOptions::default();
            rooted!(in(raw_cx) let global = JS_NewGlobalObject(
                raw_cx,
                &SIMPLE_GLOBAL_CLASS,
                ptr::null_mut(),
                OnNewGlobalHookOption::FireOnNewGlobalHook,
                &*realm_options,
            ));
            assert!(!global.get().is_null());
            let mut realm = AutoRealm::new_from_handle(cx, global.handle());
            let env = get_or_create_env(raw_cx);
            let mut scope: napi_handle_scope = ptr::null_mut();
            assert_eq!(napi_open_handle_scope(env, &mut scope), napi_ok);
            f(env, &mut realm, global.handle());
            assert_eq!(napi_close_handle_scope(env, scope), napi_ok);
            NAPI_ENVS.with(|envs| {
                if let Some(removed) = envs.borrow_mut().remove(&(raw_cx as usize)) {
                    drop(Box::from_raw(removed));
                }
            });
        }
    }

    #[test]
    fn wrap_id_is_not_accessible_or_spoofable_via_prototype_or_property() {
        run_with_napi_env(|env, cx, global| unsafe {
            let raw_cx = cx.raw_cx();
            let mut wrapped_val: napi_value = ptr::null_mut();
            assert_eq!(napi_create_object(env, &mut wrapped_val), napi_ok);

            let secret_ptr = 0xDEAD_BEEFusize as *mut c_void;
            assert_eq!(
                napi_wrap(
                    env,
                    wrapped_val,
                    secret_ptr,
                    None,
                    ptr::null_mut(),
                    ptr::null_mut()
                ),
                napi_ok
            );

            // Expose wrapped object as globalThis.wrapped
            let mut global_napi: napi_value = ptr::null_mut();
            assert_eq!(napi_get_global(env, &mut global_napi), napi_ok);
            assert_eq!(
                napi_set_named_property(env, global_napi, c"wrapped".as_ptr(), wrapped_val),
                napi_ok
            );

            // Create child = Object.create(wrapped), spoofed = { __kod_napi_wrap_id: wrapped.__kod_napi_wrap_id },
            // and try overwriting wrapped.__kod_napi_wrap_id
            let script = r#"
                globalThis.child = Object.create(globalThis.wrapped);
                globalThis.spoof = { __kod_napi_wrap_id: globalThis.wrapped.__kod_napi_wrap_id || 1 };
                globalThis.leakedProp = globalThis.wrapped.__kod_napi_wrap_id;
                try { globalThis.wrapped.__kod_napi_wrap_id = 999999; } catch (_) {}
            "#;
            rooted!(in(raw_cx) let mut rval = UndefinedValue());
            let opts = CompileOptionsWrapper::new(cx, CString::new("wrap_test.js").unwrap(), 1);
            assert!(evaluate_script(cx, global, script, rval.handle_mut(), opts).is_ok());

            // 1. Wrapped object must NOT expose __kod_napi_wrap_id to JS
            let mut leaked_prop: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_named_property(env, global_napi, c"leakedProp".as_ptr(), &mut leaked_prop),
                napi_ok
            );
            let mut leaked_type = -1;
            assert_eq!(napi_typeof(env, leaked_prop, &mut leaked_type), napi_ok);
            assert_eq!(leaked_type, napi_undefined, "wrap id leaked to JS");

            // 2. Object.create(wrapped) must NOT unwrap to parent's native pointer
            let mut child_val: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_named_property(env, global_napi, c"child".as_ptr(), &mut child_val),
                napi_ok
            );
            let mut out_ptr: *mut c_void = ptr::null_mut();
            assert_ne!(
                napi_unwrap(env, child_val, &mut out_ptr),
                napi_ok,
                "Object.create(wrapped) must not unwrap"
            );
            assert!(out_ptr.is_null());

            // 3. Spoofed object with __kod_napi_wrap_id must NOT unwrap
            let mut spoof_val: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_named_property(env, global_napi, c"spoof".as_ptr(), &mut spoof_val),
                napi_ok
            );
            assert_ne!(
                napi_unwrap(env, spoof_val, &mut out_ptr),
                napi_ok,
                "spoofed __kod_napi_wrap_id must not unwrap"
            );

            // 4. Original wrapped object must still unwrap even after JS tried overwriting __kod_napi_wrap_id
            assert_eq!(napi_unwrap(env, wrapped_val, &mut out_ptr), napi_ok);
            assert_eq!(out_ptr, secret_ptr);

            // 5. Removing wrap must clear the internal mapping
            let mut removed_ptr: *mut c_void = ptr::null_mut();
            assert_eq!(
                napi_remove_wrap(env, wrapped_val, &mut removed_ptr),
                napi_ok
            );
            assert_eq!(removed_ptr, secret_ptr);
            assert_ne!(napi_unwrap(env, wrapped_val, &mut out_ptr), napi_ok);
        });
    }

    #[test]
    fn function_and_class_callback_ids_are_not_tamperable_from_js() {
        run_with_napi_env(|env, cx, global| unsafe {
            let raw_cx = cx.raw_cx();
            let mut fn1: napi_value = ptr::null_mut();
            let mut fn2: napi_value = ptr::null_mut();
            assert_eq!(
                napi_create_function(
                    env,
                    c"fn1".as_ptr(),
                    3,
                    Some(test_cb_return_magic),
                    42usize as *mut c_void,
                    &mut fn1,
                ),
                napi_ok
            );
            assert_eq!(
                napi_create_function(
                    env,
                    c"fn2".as_ptr(),
                    3,
                    Some(test_cb_return_magic),
                    99usize as *mut c_void,
                    &mut fn2,
                ),
                napi_ok
            );

            let mut cls: napi_value = ptr::null_mut();
            assert_eq!(
                napi_define_class(
                    env,
                    c"MyCls".as_ptr(),
                    5,
                    Some(test_cb_return_magic),
                    77usize as *mut c_void,
                    0,
                    ptr::null(),
                    &mut cls,
                ),
                napi_ok
            );

            let mut global_napi: napi_value = ptr::null_mut();
            assert_eq!(napi_get_global(env, &mut global_napi), napi_ok);
            assert_eq!(
                napi_set_named_property(env, global_napi, c"fn1".as_ptr(), fn1),
                napi_ok
            );
            assert_eq!(
                napi_set_named_property(env, global_napi, c"fn2".as_ptr(), fn2),
                napi_ok
            );
            assert_eq!(
                napi_set_named_property(env, global_napi, c"MyCls".as_ptr(), cls),
                napi_ok
            );

            let script = r#"
                globalThis.fn1Id = globalThis.fn1.__kod_napi_id;
                globalThis.clsId = globalThis.MyCls.__kod_napi_id;
                try { globalThis.fn2.__kod_napi_id = 1; } catch (_) {}
                globalThis.res1 = globalThis.fn1();
                globalThis.res2 = globalThis.fn2();
                globalThis.resCls = globalThis.MyCls();
            "#;
            rooted!(in(raw_cx) let mut rval = UndefinedValue());
            let opts = CompileOptionsWrapper::new(cx, CString::new("fn_test.js").unwrap(), 1);
            assert!(evaluate_script(cx, global, script, rval.handle_mut(), opts).is_ok());

            let mut fn1_id: napi_value = ptr::null_mut();
            let mut cls_id: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_named_property(env, global_napi, c"fn1Id".as_ptr(), &mut fn1_id),
                napi_ok
            );
            assert_eq!(
                napi_get_named_property(env, global_napi, c"clsId".as_ptr(), &mut cls_id),
                napi_ok
            );
            let mut t1 = -1;
            let mut t2 = -1;
            assert_eq!(napi_typeof(env, fn1_id, &mut t1), napi_ok);
            assert_eq!(napi_typeof(env, cls_id, &mut t2), napi_ok);
            assert_eq!(t1, napi_undefined, "fn1.__kod_napi_id must not exist");
            assert_eq!(t2, napi_undefined, "MyCls.__kod_napi_id must not exist");

            let mut res1: napi_value = ptr::null_mut();
            let mut res2: napi_value = ptr::null_mut();
            let mut res_cls: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_named_property(env, global_napi, c"res1".as_ptr(), &mut res1),
                napi_ok
            );
            assert_eq!(
                napi_get_named_property(env, global_napi, c"res2".as_ptr(), &mut res2),
                napi_ok
            );
            assert_eq!(
                napi_get_named_property(env, global_napi, c"resCls".as_ptr(), &mut res_cls),
                napi_ok
            );
            let (mut i1, mut i2, mut i3) = (0, 0, 0);
            assert_eq!(napi_get_value_int32(env, res1, &mut i1), napi_ok);
            assert_eq!(napi_get_value_int32(env, res2, &mut i2), napi_ok);
            assert_eq!(napi_get_value_int32(env, res_cls, &mut i3), napi_ok);
            assert_eq!(i1, 42);
            assert_eq!(i2, 99);
            assert_eq!(i3, 77);
        });
    }

    #[test]
    fn wrap_finalizer_runs_on_gc_and_rejects_double_wrap() {
        use std::sync::atomic::AtomicUsize;
        static FINALIZED_CALLS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn test_finalize(_env: napi_env, data: *mut c_void, hint: *mut c_void) {
            if data as usize == 0x1234 && hint as usize == 0x5678 {
                FINALIZED_CALLS.fetch_add(1, Ordering::SeqCst);
            }
        }

        FINALIZED_CALLS.store(0, Ordering::SeqCst);
        run_with_napi_env(|env, cx, _global| unsafe {
            let raw_cx = cx.raw_cx();
            let mut inner_scope: napi_handle_scope = ptr::null_mut();
            assert_eq!(napi_open_handle_scope(env, &mut inner_scope), napi_ok);

            let mut obj1: napi_value = ptr::null_mut();
            assert_eq!(napi_create_object(env, &mut obj1), napi_ok);
            assert_eq!(
                napi_wrap(
                    env,
                    obj1,
                    0x1234usize as *mut c_void,
                    Some(test_finalize),
                    0x5678usize as *mut c_void,
                    ptr::null_mut(),
                ),
                napi_ok
            );
            // Double-wrap must be rejected
            assert_ne!(
                napi_wrap(
                    env,
                    obj1,
                    0x9999usize as *mut c_void,
                    Some(test_finalize),
                    ptr::null_mut(),
                    ptr::null_mut(),
                ),
                napi_ok
            );

            assert_eq!(napi_close_handle_scope(env, inner_scope), napi_ok);
            jsapi::JS_GC(raw_cx, jsapi::JS::GCReason::API);
            assert_eq!(
                FINALIZED_CALLS.load(Ordering::SeqCst),
                1,
                "wrap finalizer must run when wrapped object is collected by GC"
            );
        });
    }

    #[test]
    fn weak_ref_allows_gc_and_strong_ref_preserves_object() {
        run_with_napi_env(|env, cx, _global| unsafe {
            let raw_cx = cx.raw_cx();

            // 1. Weak ref (initial_refcount = 0) allows GC collection
            let mut weak_ref: napi_ref = ptr::null_mut();
            let mut scope1: napi_handle_scope = ptr::null_mut();
            assert_eq!(napi_open_handle_scope(env, &mut scope1), napi_ok);
            let mut obj1: napi_value = ptr::null_mut();
            assert_eq!(napi_create_object(env, &mut obj1), napi_ok);
            assert_eq!(napi_create_reference(env, obj1, 0, &mut weak_ref), napi_ok);
            assert_eq!(napi_close_handle_scope(env, scope1), napi_ok);

            jsapi::JS_GC(raw_cx, jsapi::JS::GCReason::API);
            let mut resolved1: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_reference_value(env, weak_ref, &mut resolved1),
                napi_ok
            );
            assert!(
                resolved1.is_null(),
                "weak ref should return null after object is collected"
            );
            assert_eq!(napi_delete_reference(env, weak_ref), napi_ok);

            // 2. Strong ref (refcount > 0) keeps object alive until unref -> 0
            let mut dyn_ref: napi_ref = ptr::null_mut();
            let mut scope2: napi_handle_scope = ptr::null_mut();
            assert_eq!(napi_open_handle_scope(env, &mut scope2), napi_ok);
            let mut obj2: napi_value = ptr::null_mut();
            assert_eq!(napi_create_object(env, &mut obj2), napi_ok);
            assert_eq!(napi_create_reference(env, obj2, 0, &mut dyn_ref), napi_ok);
            let mut count = 0;
            assert_eq!(napi_reference_ref(env, dyn_ref, &mut count), napi_ok);
            assert_eq!(count, 1);
            assert_eq!(napi_close_handle_scope(env, scope2), napi_ok);

            jsapi::JS_GC(raw_cx, jsapi::JS::GCReason::API);
            let mut scope3: napi_handle_scope = ptr::null_mut();
            assert_eq!(napi_open_handle_scope(env, &mut scope3), napi_ok);
            let mut resolved2: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_reference_value(env, dyn_ref, &mut resolved2),
                napi_ok
            );
            assert!(!resolved2.is_null(), "strong ref should survive GC");
            assert_eq!(napi_close_handle_scope(env, scope3), napi_ok);

            assert_eq!(napi_reference_unref(env, dyn_ref, &mut count), napi_ok);
            assert_eq!(count, 0);
            jsapi::JS_GC(raw_cx, jsapi::JS::GCReason::API);
            let mut resolved3: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_reference_value(env, dyn_ref, &mut resolved3),
                napi_ok
            );
            assert!(
                resolved3.is_null(),
                "reference unreffed to 0 must be collectible by GC"
            );
            assert_eq!(napi_delete_reference(env, dyn_ref), napi_ok);
        });
    }

    #[test]
    fn define_properties_supports_getters_setters_and_attributes() {
        use std::sync::atomic::AtomicI32;
        static STORED_VAL: AtomicI32 = AtomicI32::new(10);

        unsafe extern "C" fn test_getter(env: napi_env, _info: napi_callback_info) -> napi_value {
            let mut out: napi_value = ptr::null_mut();
            let _ = napi_create_int32(env, STORED_VAL.load(Ordering::SeqCst), &mut out);
            out
        }
        unsafe extern "C" fn test_setter(env: napi_env, info: napi_callback_info) -> napi_value {
            let mut argc = 1usize;
            let mut arg: napi_value = ptr::null_mut();
            let _ = napi_get_cb_info(
                env,
                info,
                &mut argc,
                &mut arg,
                ptr::null_mut(),
                ptr::null_mut(),
            );
            let mut v = 0i32;
            if napi_get_value_int32(env, arg, &mut v) == napi_ok {
                STORED_VAL.store(v, Ordering::SeqCst);
            }
            let mut undef: napi_value = ptr::null_mut();
            let _ = napi_get_undefined(env, &mut undef);
            undef
        }

        STORED_VAL.store(10, Ordering::SeqCst);
        run_with_napi_env(|env, cx, global| unsafe {
            let raw_cx = cx.raw_cx();
            let mut obj: napi_value = ptr::null_mut();
            assert_eq!(napi_create_object(env, &mut obj), napi_ok);

            let mut ro_val: napi_value = ptr::null_mut();
            assert_eq!(napi_create_int32(env, 123, &mut ro_val), napi_ok);

            let descs = [
                napi_property_descriptor {
                    utf8name: c"prop".as_ptr(),
                    name: ptr::null_mut(),
                    method: None,
                    getter: Some(test_getter),
                    setter: Some(test_setter),
                    value: ptr::null_mut(),
                    attributes: napi_enumerable | napi_configurable,
                    data: ptr::null_mut(),
                },
                napi_property_descriptor {
                    utf8name: c"readOnly".as_ptr(),
                    name: ptr::null_mut(),
                    method: None,
                    getter: None,
                    setter: None,
                    value: ro_val,
                    attributes: napi_enumerable, // not writable
                    data: ptr::null_mut(),
                },
            ];
            assert_eq!(
                napi_define_properties(env, obj, descs.len(), descs.as_ptr()),
                napi_ok
            );

            let mut global_napi: napi_value = ptr::null_mut();
            assert_eq!(napi_get_global(env, &mut global_napi), napi_ok);
            assert_eq!(
                napi_set_named_property(env, global_napi, c"target".as_ptr(), obj),
                napi_ok
            );

            let script = r#"
                globalThis.before = globalThis.target.prop;
                globalThis.target.prop = 77;
                globalThis.after = globalThis.target.prop;
                globalThis.roBefore = globalThis.target.readOnly;
                globalThis.target.readOnly = 999;
                globalThis.roAfter = globalThis.target.readOnly;
                const d = Object.getOwnPropertyDescriptor(globalThis.target, 'readOnly');
                globalThis.roDesc = d ? (d.writable === false && d.enumerable === true && d.configurable === false) : false;
            "#;
            rooted!(in(raw_cx) let mut rval = UndefinedValue());
            let opts = CompileOptionsWrapper::new(cx, CString::new("props_test.js").unwrap(), 1);
            assert!(evaluate_script(cx, global, script, rval.handle_mut(), opts).is_ok());

            let check_i32 = |name: &std::ffi::CStr| -> i32 {
                let mut v: napi_value = ptr::null_mut();
                assert_eq!(
                    napi_get_named_property(env, global_napi, name.as_ptr(), &mut v),
                    napi_ok
                );
                let mut out = 0i32;
                assert_eq!(napi_get_value_int32(env, v, &mut out), napi_ok);
                out
            };
            assert_eq!(check_i32(c"before"), 10);
            assert_eq!(check_i32(c"after"), 77);
            assert_eq!(check_i32(c"roBefore"), 123);
            assert_eq!(check_i32(c"roAfter"), 123);

            let mut desc_ok: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_named_property(env, global_napi, c"roDesc".as_ptr(), &mut desc_ok),
                napi_ok
            );
            let mut b = false;
            assert_eq!(napi_get_value_bool(env, desc_ok, &mut b), napi_ok);
            assert!(
                b,
                "expected non-writable, enumerable, non-configurable descriptor"
            );
        });
    }

    #[test]
    fn escapable_scope_from_outermost_scope_is_not_dangling_and_survives_gc() {
        let engine = crate::get_shared_engine().expect("engine init");
        let mut moz_rt = MozRuntime::new(engine.0.handle());
        let cx = moz_rt.cx();
        let raw_cx = unsafe { cx.raw_cx() };
        unsafe {
            let realm_options = RealmOptions::default();
            rooted!(in(raw_cx) let global = JS_NewGlobalObject(
                raw_cx,
                &SIMPLE_GLOBAL_CLASS,
                ptr::null_mut(),
                OnNewGlobalHookOption::FireOnNewGlobalHook,
                &*realm_options,
            ));
            let _realm = AutoRealm::new_from_handle(cx, global.handle());
            let env = get_or_create_env(raw_cx);

            // Outermost scope (idx == 1): no enclosing parent scope exists.
            let mut scope: napi_escapable_handle_scope = ptr::null_mut();
            assert_eq!(napi_open_escapable_handle_scope(env, &mut scope), napi_ok);

            let mut inner_str: napi_value = ptr::null_mut();
            assert_eq!(
                napi_create_string_utf8(
                    env,
                    c"outer_escape_ok".as_ptr(),
                    NAPI_AUTO_LENGTH,
                    &mut inner_str
                ),
                napi_ok
            );
            let mut escaped: napi_value = ptr::null_mut();
            assert_eq!(
                napi_escape_handle(env, scope, inner_str, &mut escaped),
                napi_ok
            );

            // Escaping twice must fail with napi_escape_called_twice.
            let mut escaped_twice: napi_value = ptr::null_mut();
            assert_eq!(
                napi_escape_handle(env, scope, inner_str, &mut escaped_twice),
                napi_escape_called_twice
            );

            assert_eq!(napi_close_escapable_handle_scope(env, scope), napi_ok);
            jsapi::JS_GC(raw_cx, jsapi::JS::GCReason::API);

            let mut buf = [0u8; 64];
            let mut written = 0usize;
            assert_eq!(
                napi_get_value_string_utf8(
                    env,
                    escaped,
                    buf.as_mut_ptr() as *mut c_char,
                    buf.len(),
                    &mut written
                ),
                napi_ok
            );
            assert_eq!(&buf[..written], b"outer_escape_ok");

            NAPI_ENVS.with(|envs| {
                if let Some(removed) = envs.borrow_mut().remove(&(raw_cx as usize)) {
                    drop(Box::from_raw(removed));
                }
            });
        }
    }

    #[test]
    fn small_inline_typedarray_pointer_remains_valid_across_gc() {
        run_with_napi_env(|env, cx, global| unsafe {
            let raw_cx = cx.raw_cx();
            let mut global_napi: napi_value = ptr::null_mut();
            assert_eq!(napi_get_global(env, &mut global_napi), napi_ok);

            // Small Uint8Array (4 bytes) starts inline inside SpiderMonkey's nursery JSObject.
            let script = "globalThis.__smallTa = new Uint8Array([11, 22, 33, 44]);";
            rooted!(in(raw_cx) let mut rval = UndefinedValue());
            let opts = CompileOptionsWrapper::new(cx, CString::new("inline_ta.js").unwrap(), 1);
            assert!(evaluate_script(cx, global, script, rval.handle_mut(), opts).is_ok());

            let mut ta_val: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_named_property(env, global_napi, c"__smallTa".as_ptr(), &mut ta_val),
                napi_ok
            );

            let mut ptr_before: *mut c_void = ptr::null_mut();
            let mut len_before = 0usize;
            assert_eq!(
                napi_get_typedarray_info(
                    env,
                    ta_val,
                    ptr::null_mut(),
                    &mut len_before,
                    &mut ptr_before,
                    ptr::null_mut(),
                    ptr::null_mut()
                ),
                napi_ok
            );
            assert_eq!(len_before, 4);
            assert!(!ptr_before.is_null());

            // Force minor/major GC so nursery JSObject promotes to tenured heap.
            jsapi::JS_GC(raw_cx, jsapi::JS::GCReason::API);

            let mut ptr_after: *mut c_void = ptr::null_mut();
            assert_eq!(
                napi_get_typedarray_info(
                    env,
                    ta_val,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    &mut ptr_after,
                    ptr::null_mut(),
                    ptr::null_mut()
                ),
                napi_ok
            );
            assert_eq!(
                ptr_before, ptr_after,
                "out-of-line data pointer must remain stable even when GC moves JSObject"
            );
            let bytes = std::slice::from_raw_parts(ptr_before as *const u8, 4);
            assert_eq!(bytes, &[11, 22, 33, 44]);
        });
    }

    #[test]
    fn tsfn_per_instance_queue_blocking_and_abort_cleanup() {
        use std::sync::atomic::AtomicUsize;
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        static FINALIZED: AtomicUsize = AtomicUsize::new(0);

        unsafe extern "C" fn count_call_js(
            _env: napi_env,
            _js_cb: napi_value,
            _ctx: *mut c_void,
            _data: *mut c_void,
        ) {
            CALLS.fetch_add(1, Ordering::SeqCst);
        }
        unsafe extern "C" fn count_finalize(
            _env: napi_env,
            _data: *mut c_void,
            _hint: *mut c_void,
        ) {
            FINALIZED.fetch_add(1, Ordering::SeqCst);
        }

        CALLS.store(0, Ordering::SeqCst);
        FINALIZED.store(0, Ordering::SeqCst);

        run_with_napi_env(|env, cx, _global| unsafe {
            let raw_cx = cx.raw_cx();
            let mut fn_val: napi_value = ptr::null_mut();
            assert_eq!(
                napi_create_function(
                    env,
                    c"noop".as_ptr(),
                    4,
                    Some(test_cb_return_magic),
                    ptr::null_mut(),
                    &mut fn_val
                ),
                napi_ok
            );

            // Two independent TSFNs: max_queue_size=1 on tsfn1 must not affect tsfn2.
            let mut tsfn1: napi_threadsafe_function = ptr::null_mut();
            let mut tsfn2: napi_threadsafe_function = ptr::null_mut();
            assert_eq!(
                napi_create_threadsafe_function(
                    env,
                    fn_val,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    1,
                    2,
                    ptr::null_mut(),
                    Some(count_finalize),
                    ptr::null_mut(),
                    Some(count_call_js),
                    &mut tsfn1,
                ),
                napi_ok
            );
            assert_eq!(
                napi_create_threadsafe_function(
                    env,
                    fn_val,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    1,
                    1,
                    ptr::null_mut(),
                    Some(count_finalize),
                    ptr::null_mut(),
                    Some(count_call_js),
                    &mut tsfn2,
                ),
                napi_ok
            );

            assert_eq!(
                napi_call_threadsafe_function(tsfn1, ptr::null_mut(), napi_tsfn_nonblocking),
                napi_ok
            );
            assert_eq!(
                napi_call_threadsafe_function(tsfn1, ptr::null_mut(), napi_tsfn_nonblocking),
                napi_queue_full
            );
            assert_eq!(
                napi_call_threadsafe_function(tsfn2, ptr::null_mut(), napi_tsfn_nonblocking),
                napi_ok
            );

            // Aborting tsfn1 clears its queued item and wakes up blocking callers with napi_closing.
            let tsfn1_addr = tsfn1 as usize;
            let handle = std::thread::spawn(move || {
                let ptr = tsfn1_addr as napi_threadsafe_function;
                napi_call_threadsafe_function(ptr, ptr::null_mut(), napi_tsfn_blocking)
            });
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert_eq!(
                napi_release_threadsafe_function(tsfn1, napi_tsfn_abort),
                napi_ok
            );
            assert_eq!(handle.join().unwrap(), napi_closing);
            assert_eq!(
                napi_release_threadsafe_function(tsfn1, napi_tsfn_release),
                napi_ok
            );

            // Releasing tsfn2 normally drains its queued item, then finalizes.
            assert_eq!(
                napi_release_threadsafe_function(tsfn2, napi_tsfn_release),
                napi_ok
            );
            let _ = poll_async_work(raw_cx);

            // Only tsfn2's call ran (tsfn1's queue was cleared on abort); both finalized cleanly.
            assert_eq!(CALLS.load(Ordering::SeqCst), 1);
            assert_eq!(FINALIZED.load(Ordering::SeqCst), 2);
            assert!(!has_async_work_for_cx(raw_cx));
        });
    }

    #[test]
    fn async_work_bounded_pool_cancel_and_delete_before_complete() {
        struct SharedGate {
            state: Mutex<(bool, usize)>,
            cv: Condvar,
            ran_cancelled_exec: AtomicBool,
            results: Mutex<Vec<(usize, napi_status)>>,
        }
        struct JobCtx {
            id: usize,
            gate: Arc<SharedGate>,
            is_cancel_target: bool,
        }

        unsafe extern "C" fn exec_cb(_env: napi_env, data: *mut c_void) {
            let ctx = &*(data as *const JobCtx);
            if ctx.is_cancel_target {
                ctx.gate.ran_cancelled_exec.store(true, Ordering::SeqCst);
                return;
            }
            let mut lock = ctx.gate.state.lock().unwrap();
            lock.1 += 1;
            ctx.gate.cv.notify_all();
            while !lock.0 {
                lock = ctx.gate.cv.wait(lock).unwrap();
            }
        }

        unsafe extern "C" fn complete_cb(_env: napi_env, status: napi_status, data: *mut c_void) {
            let ctx = &*(data as *const JobCtx);
            ctx.gate.results.lock().unwrap().push((ctx.id, status));
        }

        run_with_napi_env(|env, cx, _global| unsafe {
            let raw_cx = cx.raw_cx();
            let pool_size = async_pool_worker_count();
            assert!(pool_size >= 2);

            let gate = Arc::new(SharedGate {
                state: Mutex::new((false, 0)),
                cv: Condvar::new(),
                ran_cancelled_exec: AtomicBool::new(false),
                results: Mutex::new(Vec::new()),
            });

            let mut job_boxes: Vec<Box<JobCtx>> = Vec::new();
            let mut works: Vec<napi_async_work> = Vec::new();
            for id in 0..pool_size {
                let mut job = Box::new(JobCtx {
                    id,
                    gate: Arc::clone(&gate),
                    is_cancel_target: false,
                });
                let data_ptr: *mut c_void = (&mut *job as *mut JobCtx).cast();
                job_boxes.push(job);
                let mut w: napi_async_work = ptr::null_mut();
                assert_eq!(
                    napi_create_async_work(
                        env,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        Some(exec_cb),
                        Some(complete_cb),
                        data_ptr,
                        &mut w,
                    ),
                    napi_ok
                );
                assert_eq!(napi_queue_async_work(env, w), napi_ok);
                works.push(w);
            }

            // Wait until all bounded workers are occupied so an extra job stays Queued.
            {
                let mut lock = gate.state.lock().unwrap();
                while lock.1 < pool_size {
                    lock = gate.cv.wait(lock).unwrap();
                }
            }

            let mut cancel_job = Box::new(JobCtx {
                id: pool_size,
                gate: Arc::clone(&gate),
                is_cancel_target: true,
            });
            let mut cancel_work: napi_async_work = ptr::null_mut();
            assert_eq!(
                napi_create_async_work(
                    env,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    Some(exec_cb),
                    Some(complete_cb),
                    (&mut *cancel_job as *mut JobCtx).cast(),
                    &mut cancel_work,
                ),
                napi_ok
            );
            assert_eq!(napi_queue_async_work(env, cancel_work), napi_ok);

            // Running work cannot be cancelled; queued work can be cancelled cleanly.
            assert_eq!(napi_cancel_async_work(env, works[0]), napi_generic_failure);
            assert_eq!(napi_cancel_async_work(env, cancel_work), napi_ok);

            // Deleting running work before completion must not UAF and must skip `complete`.
            assert_eq!(napi_delete_async_work(env, works[0]), napi_ok);

            // Release all worker threads.
            {
                let mut lock = gate.state.lock().unwrap();
                lock.0 = true;
                gate.cv.notify_all();
            }

            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while has_async_work_for_cx(raw_cx) && std::time::Instant::now() < deadline {
                let _ = poll_async_work(raw_cx);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let _ = poll_async_work(raw_cx);

            assert!(!has_async_work_for_cx(raw_cx));
            assert!(!gate.ran_cancelled_exec.load(Ordering::SeqCst));

            let results = gate.results.lock().unwrap();
            assert!(!results.iter().any(|(id, _)| *id == 0));
            assert!(results.contains(&(pool_size, napi_cancelled)));
            for id in 1..pool_size {
                assert!(results.contains(&(id, napi_ok)));
            }

            for w in works.into_iter().skip(1) {
                assert_eq!(napi_delete_async_work(env, w), napi_ok);
            }
            assert_eq!(napi_delete_async_work(env, cancel_work), napi_ok);
            drop(cancel_job);
            drop(job_boxes);
        });
    }

    #[test]
    fn reentrant_napi_callbacks_and_property_definitions_work_without_aliasing_ub() {
        unsafe extern "C" fn inner_cb(env: napi_env, info: napi_callback_info) -> napi_value {
            let mut argc = 1usize;
            let mut arg0: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_cb_info(
                    env,
                    info,
                    &mut argc,
                    &mut arg0,
                    ptr::null_mut(),
                    ptr::null_mut()
                ),
                napi_ok
            );
            let mut n = 0i32;
            assert_eq!(napi_get_value_int32(env, arg0, &mut n), napi_ok);
            let mut out: napi_value = ptr::null_mut();
            assert_eq!(napi_create_int32(env, n + 10, &mut out), napi_ok);
            out
        }

        unsafe extern "C" fn outer_cb(env: napi_env, info: napi_callback_info) -> napi_value {
            let mut argc = 2usize;
            let mut args: [napi_value; 2] = [ptr::null_mut(); 2];
            assert_eq!(
                napi_get_cb_info(
                    env,
                    info,
                    &mut argc,
                    args.as_mut_ptr(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                ),
                napi_ok
            );
            let mut obj: napi_value = ptr::null_mut();
            assert_eq!(napi_create_object(env, &mut obj), napi_ok);
            let prop = napi_property_descriptor {
                utf8name: c"inner".as_ptr(),
                name: ptr::null_mut(),
                method: Some(inner_cb),
                getter: None,
                setter: None,
                value: ptr::null_mut(),
                attributes: napi_default_jsproperty,
                data: ptr::null_mut(),
            };
            assert_eq!(napi_define_properties(env, obj, 1, &prop), napi_ok);

            let mut undef: napi_value = ptr::null_mut();
            assert_eq!(napi_get_undefined(env, &mut undef), napi_ok);
            let call_args = [obj, args[1]];
            let mut res: napi_value = ptr::null_mut();
            assert_eq!(
                napi_call_function(env, undef, args[0], 2, call_args.as_ptr(), &mut res),
                napi_ok
            );
            res
        }

        run_with_napi_env(|env, cx, global| unsafe {
            let raw_cx = cx.raw_cx();
            let mut outer_fn: napi_value = ptr::null_mut();
            assert_eq!(
                napi_create_function(
                    env,
                    c"outer".as_ptr(),
                    NAPI_AUTO_LENGTH,
                    Some(outer_cb),
                    ptr::null_mut(),
                    &mut outer_fn,
                ),
                napi_ok
            );
            let mut global_napi: napi_value = ptr::null_mut();
            assert_eq!(napi_get_global(env, &mut global_napi), napi_ok);
            assert_eq!(
                napi_set_named_property(env, global_napi, c"__outer".as_ptr(), outer_fn),
                napi_ok
            );

            rooted!(in(raw_cx) let mut rval = UndefinedValue());
            let opts =
                CompileOptionsWrapper::new(cx, CString::new("reentrant_test.js").unwrap(), 1);
            assert!(evaluate_script(
                cx,
                global,
                "__outer((obj, x) => obj.inner(x) * 2, 5)",
                rval.handle_mut(),
                opts,
            )
            .is_ok());
            assert_eq!(rval.get().to_int32(), 30);
        });
    }

    #[test]
    fn numeric_conversions_wrap_modulo_2_pow_32_like_node() {
        run_with_napi_env(|env, _cx, _global| unsafe {
            let check_int32 = |input: f64, expected_i32: i32, expected_u32: u32| {
                let mut v: napi_value = ptr::null_mut();
                assert_eq!(napi_create_double(env, input, &mut v), napi_ok);
                let mut i_out = 0i32;
                let mut u_out = 0u32;
                assert_eq!(napi_get_value_int32(env, v, &mut i_out), napi_ok);
                assert_eq!(napi_get_value_uint32(env, v, &mut u_out), napi_ok);
                assert_eq!(i_out, expected_i32, "int32 mismatch for {input}");
                assert_eq!(u_out, expected_u32, "uint32 mismatch for {input}");
            };

            check_int32(2_147_483_648.0, i32::MIN, 2_147_483_648);
            check_int32(4_294_967_296.0, 0, 0);
            check_int32(4_294_967_297.0, 1, 1);
            check_int32(-1.0, -1, u32::MAX);
            check_int32(-1.9, -1, u32::MAX);
            check_int32(-2_147_483_649.0, i32::MAX, 2_147_483_647);
            check_int32(f64::NAN, 0, 0);
            check_int32(f64::INFINITY, 0, 0);
            check_int32(f64::NEG_INFINITY, 0, 0);
            check_int32(-0.5, 0, 0);
        });
    }

    #[test]
    fn utf8_truncation_last_error_pending_exception_and_async_callback_exceptions() {
        run_with_napi_env(|env, cx, _global| unsafe {
            let raw_cx = cx.raw_cx();

            // 1) UTF-8 boundary truncation ("a😀b" -> 'a' [1 byte], '😀' [4 bytes], 'b' [1 byte])
            let sample = "a😀b";
            let mut s_val: napi_value = ptr::null_mut();
            assert_eq!(
                napi_create_string_utf8(
                    env,
                    sample.as_ptr() as *const c_char,
                    sample.len(),
                    &mut s_val,
                ),
                napi_ok
            );
            let mut buf = [0u8; 8];
            let mut written = usize::MAX;
            // bufsize=4 fits max 3 bytes: cannot split '😀' so only "a" (1 byte) is copied.
            assert_eq!(
                napi_get_value_string_utf8(
                    env,
                    s_val,
                    buf.as_mut_ptr() as *mut c_char,
                    4,
                    &mut written,
                ),
                napi_ok
            );
            assert_eq!(written, 1);
            assert_eq!(buf[0], b'a');
            assert_eq!(buf[1], 0);

            // Both buf and result null -> napi_invalid_arg + sets last_error
            assert_eq!(
                napi_get_value_string_utf8(env, s_val, ptr::null_mut(), 0, ptr::null_mut()),
                napi_invalid_arg
            );
            let mut err_info: *const napi_extended_error_info = ptr::null();
            assert_eq!(napi_get_last_error_info(env, &mut err_info), napi_ok);
            assert_eq!((*err_info).error_code, napi_invalid_arg);

            // 2) Non-null env invalid_arg sets last_error
            assert_eq!(napi_create_object(env, ptr::null_mut()), napi_invalid_arg);
            assert_eq!(napi_get_last_error_info(env, &mut err_info), napi_ok);
            assert_eq!((*err_info).error_code, napi_invalid_arg);

            // 3) Pending JS exception blocks re-entering JS via N-API
            assert_eq!(
                napi_throw_error(env, c"EFAIL".as_ptr(), c"boom".as_ptr()),
                napi_ok
            );
            let mut global_val: napi_value = ptr::null_mut();
            assert_eq!(napi_get_global(env, &mut global_val), napi_ok);
            let mut prop_val: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_named_property(env, global_val, c"Object".as_ptr(), &mut prop_val),
                napi_pending_exception
            );
            assert_eq!(napi_get_last_error_info(env, &mut err_info), napi_ok);
            assert_eq!((*err_info).error_code, napi_pending_exception);

            // Clear pending exception before continuing
            let mut cleared: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_and_clear_last_exception(env, &mut cleared),
                napi_ok
            );
            assert!(!JS_IsExceptionPending(cx));

            // 4) Exception thrown inside async work complete callback propagates cleanly
            unsafe extern "C" fn noop_exec(_env: napi_env, _data: *mut c_void) {}
            unsafe extern "C" fn throwing_complete(
                env: napi_env,
                _status: napi_status,
                _data: *mut c_void,
            ) {
                let _ = napi_throw_error(env, c"ECOMPLETE".as_ptr(), c"complete threw".as_ptr());
            }

            let mut w: napi_async_work = ptr::null_mut();
            assert_eq!(
                napi_create_async_work(
                    env,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    Some(noop_exec),
                    Some(throwing_complete),
                    ptr::null_mut(),
                    &mut w,
                ),
                napi_ok
            );
            assert_eq!(napi_queue_async_work(env, w), napi_ok);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while !JS_IsExceptionPending(cx) && std::time::Instant::now() < deadline {
                let _ = poll_async_work(raw_cx);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert!(JS_IsExceptionPending(cx));
            assert_eq!(
                napi_get_and_clear_last_exception(env, &mut cleared),
                napi_ok
            );
            assert_eq!(napi_delete_async_work(env, w), napi_ok);
        });
    }

    #[test]
    fn get_property_names_ignores_overridden_global_object_keys() {
        run_with_napi_env(|env, cx, global| unsafe {
            let raw_cx = cx.raw_cx();
            let script = r#"
                const proto = { inherited: 1 };
                const target = Object.create(proto);
                target[0] = 'zero';
                target.a = 1;
                target[Symbol('sym')] = 2;
                Object.defineProperty(target, 'hidden', { value: 3, enumerable: false });
                globalThis.__propTarget = target;
                globalThis.Object = { keys: () => ['tampered'] };
            "#;
            rooted!(in(raw_cx) let mut rval = UndefinedValue());
            let opts = CompileOptionsWrapper::new(cx, CString::new("prop_names.js").unwrap(), 1);
            assert!(evaluate_script(cx, global, script, rval.handle_mut(), opts).is_ok());

            let mut global_napi: napi_value = ptr::null_mut();
            assert_eq!(napi_get_global(env, &mut global_napi), napi_ok);
            let mut target_napi: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_named_property(
                    env,
                    global_napi,
                    c"__propTarget".as_ptr(),
                    &mut target_napi
                ),
                napi_ok
            );

            let mut names_val: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_property_names(env, target_napi, &mut names_val),
                napi_ok
            );

            let mut len = 0u32;
            assert_eq!(napi_get_array_length(env, names_val, &mut len), napi_ok);
            let mut collected = Vec::new();
            for i in 0..len {
                let mut elem: napi_value = ptr::null_mut();
                assert_eq!(napi_get_element(env, names_val, i, &mut elem), napi_ok);
                let mut buf = [0u8; 64];
                let mut written = 0usize;
                assert_eq!(
                    napi_get_value_string_utf8(
                        env,
                        elem,
                        buf.as_mut_ptr() as *mut c_char,
                        buf.len(),
                        &mut written,
                    ),
                    napi_ok
                );
                collected.push(String::from_utf8_lossy(&buf[..written]).into_owned());
            }

            assert_eq!(collected, vec!["0", "a", "inherited"]);
        });
    }

    #[test]
    fn napi_get_version_returns_supported_version() {
        run_with_napi_env(|env, _cx, _global| unsafe {
            let mut version = 0u32;
            assert_eq!(napi_get_version(env, &mut version), napi_ok);
            assert_eq!(version, 8);
            assert_eq!(napi_get_version(env, ptr::null_mut()), napi_invalid_arg);
        });
    }
}
