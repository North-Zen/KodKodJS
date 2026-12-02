//! KodKodJS Core Runtime
//!
//! Provides SpiderMonkey isolate lifecycle management, JS execution context,
//! and event loop abstractions via `mozjs`.

use mozjs::context::JSContext;
use mozjs::conversions::jsstr_to_string;
use mozjs::gc::RootedTraceableBox;
use mozjs::glue::{CreateJobQueue, DeleteJobQueue, JobQueueTraps, RustJobQueue};
use mozjs::jsapi::{
    self, CurrentGlobalOrNull, GetExecutionGlobalFromJSMicroTask, HandleValueArray, Heap, JSTracer,
    JS_CallArgsFromVp, JS_ClearPendingException, JS_GetFunctionObject, JS_GetProperty,
    JS_NewGlobalObject, JS_SetProperty, MaybeGetHostDefinedDataFromJSMicroTask,
    MutableHandleObject, OnNewGlobalHookOption, ToMaybeWrappedJSMicroTask,
};
use mozjs::jsval::{JSVal, NullValue, ObjectValue, UndefinedValue};
use mozjs::realm::AutoRealm;
use mozjs::rooted;
use mozjs::rust::wrappers2::{
    Call, HasAnyMicroTasks, JS_DequeueNextMicroTask, JS_GetPendingException, JS_IsExceptionPending,
    JS_SetGCParameter, JobQueueIsEmpty, NewFunctionWithReserved, RunJSMicroTask, RunJobs,
    SetJobQueue, ToStringSlow,
};
use mozjs::rust::{
    evaluate_script, CompileOptionsWrapper, JSEngine, JSEngineHandle, RealmOptions,
    Runtime as MozRuntime, SIMPLE_GLOBAL_CLASS,
};
use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::mem::ManuallyDrop;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, Once, OnceLock};
use std::time::Instant;
use thiserror::Error;

mod bindings;
pub mod bundler;
pub mod child_process;
pub mod crypto;
pub mod dgram;
pub mod dns;
pub mod esm;
pub mod fs;
pub mod http;
pub mod http2;
pub mod napi;
pub mod net;
pub(crate) mod net_common;
pub mod pkg;
pub mod resolver;
pub(crate) mod runtime_state;
pub mod signals;
#[cfg(feature = "sqlite")]
pub mod sqlite;
pub mod tls;
pub mod ts;
pub mod worker;
pub mod ws;
pub mod zlib;

pub use bindings::runtime_services::take_last_test_counts;

#[derive(Error, Debug)]
pub enum CoreError {
    #[error("JS execution error: {0}")]
    ExecutionFailed(String),

    #[error("Engine initialization error: {0}")]
    EngineInit(String),

    #[error("Null global object")]
    NullGlobal,

    #[error("process exited with code {0}")]
    ProcessExit(i32),
}

fn check_requested_exit() -> Result<(), CoreError> {
    if let Some(code) = runtime_state::take_exit_code(runtime_state::current_runtime_id()) {
        return Err(CoreError::ProcessExit(code));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub enum JsResult {
    Undefined,
    Null,
    Boolean(bool),
    Int32(i32),
    Double(f64),
    String(String),
    Other,
}

pub struct RuntimeConfig {
    pub max_heap_bytes: Option<usize>,
    pub enable_jit: bool,
    pub enable_tuner: bool,
    /// Malloc-triggered GC threshold in MiB (`JSGC_MALLOC_THRESHOLD_BASE`).
    /// `None` = auto: `KOD_GC_MALLOC_THRESHOLD_MB` if set, else the tuner default.
    pub gc_malloc_threshold_mb: Option<u32>,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            max_heap_bytes: None,
            enable_jit: true,
            enable_tuner: true,
            gc_malloc_threshold_mb: None,
        }
    }
}

const ALS_SNAPSHOT_PROP: &[u8] = b"__kod_als_current_snapshot\0";

unsafe extern "C" fn jq_get_host_defined_data(
    cx: *mut jsapi::JSContext,
    incumbent_global: MutableHandleObject,
    optional_host_defined_data: MutableHandleObject,
) -> bool {
    incumbent_global.set(ptr::null_mut());
    optional_host_defined_data.set(ptr::null_mut());

    let raw_global = CurrentGlobalOrNull(cx);
    if !raw_global.is_null() {
        rooted!(in(cx) let global = raw_global);
        rooted!(in(cx) let mut snap_val = UndefinedValue());
        if JS_GetProperty(
            cx,
            global.handle().into(),
            ALS_SNAPSHOT_PROP.as_ptr() as *const std::os::raw::c_char,
            snap_val.handle_mut().into(),
        ) {
            if snap_val.get().is_object() {
                incumbent_global.set(raw_global);
                optional_host_defined_data.set(snap_val.get().to_object());
            }
        } else {
            JS_ClearPendingException(cx);
        }
    }
    true
}

unsafe extern "C" fn jq_get_host_defined_global(
    _cx: *mut jsapi::JSContext,
    _data: MutableHandleObject,
) -> bool {
    true
}

unsafe extern "C" fn jq_trace_non_gc_thing_microtask(_trc: *mut JSTracer, _value_ptr: *mut JSVal) {}

thread_local! {
    static ACTIVE_GLOBAL: Cell<*mut jsapi::JSObject> = const { Cell::new(ptr::null_mut()) };
}

struct ActiveGlobalGuard(*mut jsapi::JSObject);

impl ActiveGlobalGuard {
    fn enter(global: *mut jsapi::JSObject) -> Self {
        let prev = ACTIVE_GLOBAL.with(|cell| cell.replace(global));
        Self(prev)
    }
}

impl Drop for ActiveGlobalGuard {
    fn drop(&mut self) {
        ACTIVE_GLOBAL.with(|cell| cell.set(self.0));
    }
}

unsafe fn drain_next_ticks_for_global(cx: &mut JSContext, global: mozjs::gc::HandleObject) -> bool {
    let raw_cx = cx.raw_cx();
    let mut realm = AutoRealm::new_from_handle(cx, global);
    let realm_cx = &mut *realm;
    rooted!(in(raw_cx) let mut fn_val = UndefinedValue());
    let ok_get = JS_GetProperty(
        raw_cx,
        global.into(),
        c"__kod_drain_next_ticks".as_ptr(),
        fn_val.handle_mut().into(),
    );
    if !ok_get {
        JS_ClearPendingException(raw_cx);
        return true;
    }
    if !fn_val.get().is_object() {
        return true;
    }
    rooted!(in(raw_cx) let global_val = ObjectValue(global.get()));
    rooted!(in(raw_cx) let mut rval = UndefinedValue());
    let args = HandleValueArray::empty();
    if !Call(
        realm_cx,
        global_val.handle(),
        fn_val.handle(),
        &args,
        rval.handle_mut(),
    ) {
        if runtime_state::has_exit_requested(runtime_state::current_runtime_id()) {
            JS_ClearPendingException(raw_cx);
            return false;
        }
        let err_msg = take_and_format_pending_exception(realm_cx, global)
            .unwrap_or_else(|| "Unhandled exception in process.nextTick".to_string());
        PENDING_MICROTASK_ERROR.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_none() {
                *slot = Some(err_msg);
            }
        });
        return false;
    }
    true
}

pub(crate) unsafe fn drain_next_ticks_current_global(cx: &mut JSContext) -> bool {
    let raw_cx = cx.raw_cx();
    let raw_global = ACTIVE_GLOBAL.with(|cell| {
        let g = cell.get();
        if g.is_null() {
            CurrentGlobalOrNull(raw_cx)
        } else {
            g
        }
    });
    if raw_global.is_null() {
        return true;
    }
    rooted!(in(raw_cx) let global = raw_global);
    drain_next_ticks_for_global(cx, global.handle())
}

pub(crate) unsafe fn run_jobs_current_global(cx: &mut JSContext) {
    if !drain_next_ticks_current_global(cx) {
        return;
    }
    RunJobs(cx);
    let _ = drain_next_ticks_current_global(cx);
}

unsafe extern "C" fn jq_run_jobs(raw_cx: *mut jsapi::JSContext) {
    let Some(cx_ptr) = NonNull::new(raw_cx) else {
        return;
    };
    let mut cx = JSContext::from_ptr(cx_ptr);

    loop {
        if !drain_next_ticks_current_global(&mut cx) {
            return;
        }
        if !HasAnyMicroTasks(&cx) {
            break;
        }

        while HasAnyMicroTasks(&cx) {
            rooted!(in(raw_cx) let mut dequeued = UndefinedValue());
            JS_DequeueNextMicroTask(&cx, dequeued.handle_mut());

            let raw_job = ToMaybeWrappedJSMicroTask(&dequeued.get());
            if !HasAnyMicroTasks(&cx) {
                JobQueueIsEmpty(&cx);
            }
            if raw_job.is_null() {
                continue;
            }

            let raw_global = GetExecutionGlobalFromJSMicroTask(raw_job);
            if raw_global.is_null() {
                continue;
            }

            rooted!(in(raw_cx) let job = raw_job);
            rooted!(in(raw_cx) let global = raw_global);
            let mut realm = AutoRealm::new_from_handle(&mut cx, global.handle());

            rooted!(in(raw_cx) let mut inc_global = ptr::null_mut::<jsapi::JSObject>());
            rooted!(in(raw_cx) let mut host_data = ptr::null_mut::<jsapi::JSObject>());
            let _ = MaybeGetHostDefinedDataFromJSMicroTask(
                raw_job,
                inc_global.handle_mut().into(),
                host_data.handle_mut().into(),
            );

            rooted!(in(raw_cx) let mut prev_snap = UndefinedValue());
            let has_prev = JS_GetProperty(
                raw_cx,
                global.handle().into(),
                ALS_SNAPSHOT_PROP.as_ptr() as *const std::os::raw::c_char,
                prev_snap.handle_mut().into(),
            );
            if !has_prev {
                JS_ClearPendingException(raw_cx);
            }

            let need_als_swap = !host_data.get().is_null() || prev_snap.get().is_object();
            if need_als_swap {
                rooted!(in(raw_cx) let next_snap = if host_data.get().is_null() {
                    NullValue()
                } else {
                    ObjectValue(host_data.get())
                });
                let _ = JS_SetProperty(
                    raw_cx,
                    global.handle().into(),
                    ALS_SNAPSHOT_PROP.as_ptr() as *const std::os::raw::c_char,
                    next_snap.handle().into(),
                );
            }

            if !RunJSMicroTask(&mut realm, job.handle()) {
                let err_msg = if JS_IsExceptionPending(&realm) {
                    rooted!(in(raw_cx) let mut exc = UndefinedValue());
                    let got = JS_GetPendingException(&mut realm, exc.handle_mut());
                    JS_ClearPendingException(raw_cx);
                    if got {
                        format_js_value_as_error(&mut realm, exc.get())
                    } else {
                        "Unhandled exception in microtask".to_string()
                    }
                } else {
                    "Unhandled exception in microtask".to_string()
                };
                PENDING_MICROTASK_ERROR.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    if slot.is_none() {
                        *slot = Some(err_msg);
                    }
                });
            }

            if need_als_swap {
                let _ = JS_SetProperty(
                    raw_cx,
                    global.handle().into(),
                    ALS_SNAPSHOT_PROP.as_ptr() as *const std::os::raw::c_char,
                    prev_snap.handle().into(),
                );
            }
        }
    }
}

pub struct Runtime {
    runtime_id: runtime_state::RuntimeId,
    moz_runtime: ManuallyDrop<MozRuntime>,
    job_queue: *mut RustJobQueue,
    config: RuntimeConfig,
}

struct SyncJsEngine(JSEngine);
// SAFETY: `JSEngine` is initialized once via `SHARED_JS_ENGINE_INIT` and shut down once via
// `atexit(shutdown_shared_js_engine)` after all `Runtime`s drop; per-runtime `MozRuntime`
// instances are constructed from `engine.0.handle()` across threads.
unsafe impl Send for SyncJsEngine {}
unsafe impl Sync for SyncJsEngine {}

static JS_ENGINE_INIT_COUNT: AtomicUsize = AtomicUsize::new(0);
static SHARED_JS_ENGINE: Mutex<Option<SyncJsEngine>> = Mutex::new(None);
static SHARED_JS_ENGINE_ERROR: OnceLock<String> = OnceLock::new();
static SHARED_JS_ENGINE_INIT: Once = Once::new();

extern "C" {
    fn atexit(cb: extern "C" fn()) -> std::os::raw::c_int;
}

extern "C" fn shutdown_shared_js_engine() {
    if let Ok(mut guard) = SHARED_JS_ENGINE.lock() {
        if let Some(engine) = guard.take() {
            if engine.0.can_shutdown() {
                drop(engine);
            } else {
                // Outstanding MozRuntime handles remain (e.g. abrupt `process.exit`).
                // Avoid panicking inside an `atexit` handler during `JSEngine::drop`.
                std::mem::forget(engine);
            }
        }
    }
}

fn get_shared_engine_handle() -> Result<JSEngineHandle, CoreError> {
    SHARED_JS_ENGINE_INIT.call_once(|| {
        JS_ENGINE_INIT_COUNT.fetch_add(1, Ordering::SeqCst);
        match JSEngine::init() {
            Ok(engine) => {
                if let Ok(mut guard) = SHARED_JS_ENGINE.lock() {
                    *guard = Some(SyncJsEngine(engine));
                }
                // SAFETY: `shutdown_shared_js_engine` is an `extern "C" fn` that runs at
                // process exit before C++ static destructors registered earlier, safely calling
                // `JS_ShutDown()` when all `MozRuntime` instances have been dropped.
                unsafe {
                    atexit(shutdown_shared_js_engine);
                }
            }
            Err(_) => {
                let _ = SHARED_JS_ENGINE_ERROR
                    .set("Failed to initialize SpiderMonkey JSEngine".to_string());
            }
        }
    });

    if let Some(msg) = SHARED_JS_ENGINE_ERROR.get() {
        return Err(CoreError::EngineInit(msg.clone()));
    }

    let guard = SHARED_JS_ENGINE
        .lock()
        .map_err(|_| CoreError::EngineInit("SpiderMonkey JSEngine mutex poisoned".to_string()))?;
    let engine = guard.as_ref().ok_or_else(|| {
        CoreError::EngineInit("SpiderMonkey JSEngine already shut down".to_string())
    })?;
    Ok(engine.0.handle())
}

impl Drop for Runtime {
    fn drop(&mut self) {
        runtime_state::remove_wakeup(self.runtime_id);
        runtime_state::remove_runtime_tuner(self.runtime_id);
        http::cleanup_runtime(self.runtime_id);
        http2::cleanup_runtime(self.runtime_id);
        net::cleanup_runtime(self.runtime_id);
        tls::cleanup_runtime(self.runtime_id);
        child_process::cleanup_runtime(self.runtime_id);
        ws::cleanup_runtime(self.runtime_id);
        dgram::cleanup_runtime(self.runtime_id);
        dns::cleanup_runtime(self.runtime_id);
        worker::cleanup_runtime(self.runtime_id);
        signals::cleanup_runtime(self.runtime_id);
        runtime_state::take_exit_code(self.runtime_id);
        unsafe {
            ManuallyDrop::drop(&mut self.moz_runtime);
            if !self.job_queue.is_null() {
                DeleteJobQueue(self.job_queue);
                self.job_queue = ptr::null_mut();
            }
        }
    }
}

unsafe fn js_val_to_rust_string(cx: &mut JSContext, val: JSVal) -> String {
    if val.is_string() {
        if let Some(s) = NonNull::new(val.to_string()) {
            return jsstr_to_string(cx, s);
        }
    }
    let raw_cx = cx.raw_cx();
    rooted!(in(raw_cx) let v_root = val);
    let jsstr = ToStringSlow(cx, v_root.handle());
    if let Some(s) = NonNull::new(jsstr) {
        jsstr_to_string(cx, s)
    } else {
        JS_ClearPendingException(raw_cx);
        "<unprintable value>".to_string()
    }
}

unsafe fn format_js_value_as_error(cx: &mut JSContext, val: JSVal) -> String {
    let raw_cx = cx.raw_cx();
    if val.is_object() {
        rooted!(in(raw_cx) let obj = val.to_object());
        let get_str_prop =
            |cx: &mut JSContext, name: *const std::os::raw::c_char| -> Option<String> {
                rooted!(in(raw_cx) let mut prop = UndefinedValue());
                if JS_GetProperty(raw_cx, obj.handle().into(), name, prop.handle_mut().into()) {
                    if !prop.get().is_undefined() && !prop.get().is_null() {
                        return Some(js_val_to_rust_string(cx, prop.get()));
                    }
                } else {
                    JS_ClearPendingException(raw_cx);
                }
                None
            };
        let err_name = get_str_prop(cx, c"name".as_ptr());
        let err_msg = get_str_prop(cx, c"message".as_ptr());
        let err_stack = get_str_prop(cx, c"stack".as_ptr());
        if err_name.is_some() || err_msg.is_some() {
            let header = match (err_name, err_msg) {
                (Some(n), Some(m)) if !m.is_empty() => format!("{}: {}", n, m),
                (Some(n), _) => n,
                (None, Some(m)) => m,
                (None, None) => unreachable!(),
            };
            if let Some(st) = err_stack {
                let st_trimmed = st.trim();
                if !st_trimmed.is_empty() {
                    return format!("{}\n{}", header, st_trimmed);
                }
            }
            return header;
        }
    }
    js_val_to_rust_string(cx, val)
}

unsafe fn call_global_noargs_fn(
    cx: &mut JSContext,
    global: mozjs::gc::HandleObject,
    fn_name: &std::ffi::CStr,
    label: &str,
    rval: mozjs::gc::MutableHandleValue,
) -> Result<(), CoreError> {
    let raw_cx = cx.raw_cx();
    let mut realm = AutoRealm::new_from_handle(cx, global);
    let realm_cx = &mut *realm;
    rooted!(in(raw_cx) let mut fn_val = UndefinedValue());
    if !JS_GetProperty(
        raw_cx,
        global.into(),
        fn_name.as_ptr(),
        fn_val.handle_mut().into(),
    ) {
        let detail = take_and_format_pending_exception(realm_cx, global)
            .unwrap_or_else(|| format!("Failed reading event loop hook ({})", label));
        eprintln!("{}", detail);
        return Err(CoreError::ExecutionFailed(detail));
    }
    if !fn_val.get().is_object() {
        return Ok(());
    }
    rooted!(in(raw_cx) let global_val = ObjectValue(global.get()));
    let args = HandleValueArray::empty();
    if !Call(realm_cx, global_val.handle(), fn_val.handle(), &args, rval) {
        check_requested_exit()?;
        let detail = take_and_format_pending_exception(realm_cx, global)
            .unwrap_or_else(|| format!("Unhandled exception in event loop ({})", label));
        eprintln!("{}", detail);
        return Err(CoreError::ExecutionFailed(detail));
    }
    Ok(())
}

unsafe fn take_and_format_pending_exception(
    cx: &mut JSContext,
    global: mozjs::gc::HandleObject,
) -> Option<String> {
    let raw_cx = cx.raw_cx();
    if !JS_IsExceptionPending(cx) {
        return None;
    }
    // SpiderMonkey requires an active realm when inspecting properties or stringifying the error.
    let mut realm = AutoRealm::new_from_handle(cx, global);
    let realm_cx = &mut *realm;
    rooted!(in(raw_cx) let mut exc = UndefinedValue());
    let got = JS_GetPendingException(realm_cx, exc.handle_mut());
    JS_ClearPendingException(raw_cx);
    if !got {
        return Some("Uncaught JavaScript exception".to_string());
    }
    Some(format_js_value_as_error(realm_cx, exc.get()))
}

struct TrackedRejection {
    id: u64,
    promise: RootedTraceableBox<Heap<*mut jsapi::JSObject>>,
}

thread_local! {
    static PENDING_MICROTASK_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static UNHANDLED_REJECTIONS: RefCell<Vec<TrackedRejection>> = const { RefCell::new(Vec::new()) };
    static EXTRACTED_REJECTION_STATE: RefCell<(Option<String>, bool)> = const { RefCell::new((None, false)) };
}

struct PromiseTrackerGuard(*mut jsapi::JSContext);

impl Drop for PromiseTrackerGuard {
    fn drop(&mut self) {
        unsafe {
            jsapi::JS::SetPromiseRejectionTrackerCallback(self.0, None, ptr::null_mut());
        }
        PENDING_MICROTASK_ERROR.with(|s| *s.borrow_mut() = None);
        UNHANDLED_REJECTIONS.with(|u| u.borrow_mut().clear());
        EXTRACTED_REJECTION_STATE.with(|e| *e.borrow_mut() = (None, false));
    }
}

unsafe extern "C" fn promise_rejection_tracker(
    _cx: *mut jsapi::JSContext,
    _muted_errors: bool,
    promise: jsapi::HandleObject,
    state: jsapi::JS::PromiseRejectionHandlingState,
    _data: *mut std::ffi::c_void,
) {
    let id = jsapi::JS::GetPromiseID(promise);
    match state {
        jsapi::JS::PromiseRejectionHandlingState::Unhandled => {
            UNHANDLED_REJECTIONS.with(|list| {
                let mut list = list.borrow_mut();
                if !list.iter().any(|entry| entry.id == id) {
                    list.push(TrackedRejection {
                        id,
                        promise: RootedTraceableBox::from_box(Heap::boxed(promise.get())),
                    });
                }
            });
        }
        jsapi::JS::PromiseRejectionHandlingState::Handled => {
            UNHANDLED_REJECTIONS.with(|list| {
                list.borrow_mut().retain(|entry| entry.id != id);
            });
        }
    }
}

unsafe extern "C" fn native_capture_rejection(
    raw_cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let Some(cx_ptr) = NonNull::new(raw_cx) else {
        *vp = UndefinedValue();
        return true;
    };
    let mut cx = JSContext::from_ptr(cx_ptr);
    let args = JS_CallArgsFromVp(argc, vp);
    let reason_val = if args.argc_ > 0 {
        *args.get(0)
    } else {
        UndefinedValue()
    };
    let reason_str = format_js_value_as_error(&mut cx, reason_val);

    rooted!(in(raw_cx) let callee = args.callee());
    let mut promise_val = UndefinedValue();
    if jsapi::js::FunctionHasNativeReserved(callee.get()) {
        promise_val = *jsapi::js::GetFunctionNativeReserved(callee.get(), 0);
    }

    let raw_global = CurrentGlobalOrNull(raw_cx);
    if !raw_global.is_null() {
        rooted!(in(raw_cx) let global = raw_global);
        rooted!(in(raw_cx) let mut dispatch_fn = UndefinedValue());
        if JS_GetProperty(
            raw_cx,
            global.handle().into(),
            c"__kod_dispatch_unhandled_rejection".as_ptr(),
            dispatch_fn.handle_mut().into(),
        ) && dispatch_fn.get().is_object()
        {
            rooted!(in(raw_cx) let reason_root = reason_val);
            rooted!(in(raw_cx) let promise_root = promise_val);
            let args_arr = [reason_root.get(), promise_root.get()];
            let args_handle = HandleValueArray {
                length_: 2,
                elements_: args_arr.as_ptr() as *mut JSVal,
            };
            rooted!(in(raw_cx) let global_val = ObjectValue(global.get()));
            rooted!(in(raw_cx) let mut ret_val = UndefinedValue());
            let ok = Call(
                &mut cx,
                global_val.handle(),
                dispatch_fn.handle(),
                &args_handle,
                ret_val.handle_mut(),
            );
            if !ok {
                let err_detail = take_and_format_pending_exception(&mut cx, global.handle())
                    .unwrap_or_else(|| reason_str.clone());
                EXTRACTED_REJECTION_STATE.with(|s| {
                    *s.borrow_mut() = (Some(err_detail), false);
                });
                *vp = UndefinedValue();
                return true;
            }
            if ret_val.get().is_boolean() && ret_val.get().to_boolean() {
                EXTRACTED_REJECTION_STATE.with(|s| {
                    *s.borrow_mut() = (None, true);
                });
                *vp = UndefinedValue();
                return true;
            }
        } else {
            JS_ClearPendingException(raw_cx);
        }
    }

    EXTRACTED_REJECTION_STATE.with(|s| {
        *s.borrow_mut() = (Some(reason_str), false);
    });
    *vp = UndefinedValue();
    true
}

unsafe fn check_microtask_and_rejections(
    cx: &mut JSContext,
    global: mozjs::gc::HandleObject,
) -> Result<(), CoreError> {
    check_requested_exit()?;
    if let Some(msg) = PENDING_MICROTASK_ERROR.with(|s| s.borrow_mut().take()) {
        eprintln!("{}", msg);
        return Err(CoreError::ExecutionFailed(msg));
    }

    let pending: Vec<TrackedRejection> =
        UNHANDLED_REJECTIONS.with(|list| std::mem::take(&mut *list.borrow_mut()));
    if pending.is_empty() {
        return Ok(());
    }

    let raw_cx = cx.raw_cx();
    for entry in pending {
        EXTRACTED_REJECTION_STATE.with(|s| *s.borrow_mut() = (None, false));
        {
            let mut realm = AutoRealm::new_from_handle(cx, global);
            let realm_cx = &mut *realm;
            rooted!(in(raw_cx) let promise_obj = entry.promise.get());
            let fun = NewFunctionWithReserved(
                realm_cx,
                Some(native_capture_rejection),
                1,
                0,
                c"captureRejection".as_ptr(),
            );
            rooted!(in(raw_cx) let null_obj = ptr::null_mut::<jsapi::JSObject>());
            rooted!(in(raw_cx) let reject_fn = if fun.is_null() {
                ptr::null_mut::<jsapi::JSObject>()
            } else {
                JS_GetFunctionObject(fun)
            });
            if !reject_fn.get().is_null() {
                rooted!(in(raw_cx) let p_val = ObjectValue(promise_obj.get()));
                jsapi::js::SetFunctionNativeReserved(reject_fn.get(), 0, &p_val.get());
                let _ = jsapi::JS::AddPromiseReactions(
                    raw_cx,
                    promise_obj.handle().into(),
                    null_obj.handle().into(),
                    reject_fn.handle().into(),
                );
            }
        }
        run_jobs_current_global(cx);
        if let Some(msg) = PENDING_MICROTASK_ERROR.with(|s| s.borrow_mut().take()) {
            eprintln!("{}", msg);
            return Err(CoreError::ExecutionFailed(msg));
        }
        let (reason_opt, handled) = EXTRACTED_REJECTION_STATE.with(|s| s.borrow_mut().clone());
        if !handled {
            let detail = reason_opt.unwrap_or_else(|| "Unhandled promise rejection".to_string());
            let formatted = format!("UnhandledPromiseRejection: {}", detail);
            eprintln!("{}", formatted);
            return Err(CoreError::ExecutionFailed(formatted));
        }
    }

    Ok(())
}

unsafe extern "C" fn worker_interrupt_callback(_cx: *mut jsapi::JSContext) -> bool {
    !worker::is_worker_terminated()
}

struct WorkerCxGuard;

impl WorkerCxGuard {
    fn enter(raw_cx: *mut jsapi::JSContext, runtime_id: runtime_state::RuntimeId) -> Self {
        worker::register_worker_cx(raw_cx, runtime_id);
        Self
    }
}

impl Drop for WorkerCxGuard {
    fn drop(&mut self) {
        worker::clear_worker_cx();
    }
}

impl Runtime {
    pub fn new(config: RuntimeConfig) -> Result<Self, CoreError> {
        tracing::debug!("Initializing SpiderMonkey JSEngine");
        let engine_handle = get_shared_engine_handle()?;

        let mut moz_runtime = MozRuntime::new(engine_handle);
        let effective_heap_limit = kod_tuner::HeapGovernor::detect()
            .effective_max_heap_bytes(config.max_heap_bytes, config.enable_tuner);
        if let Some(limit_bytes) = effective_heap_limit {
            unsafe {
                JS_SetGCParameter(
                    moz_runtime.cx(),
                    jsapi::JSGCParamKey::JSGC_MAX_BYTES,
                    limit_bytes,
                );
            }
            tracing::debug!(
                max_heap_bytes = limit_bytes,
                configured_max_heap_bytes = ?config.max_heap_bytes,
                enable_tuner = config.enable_tuner,
                "Applied SpiderMonkey JSGC_MAX_BYTES"
            );
        }
        let gc_malloc_threshold_mb = kod_tuner::effective_gc_malloc_threshold_mb(
            config.gc_malloc_threshold_mb.or_else(|| {
                std::env::var("KOD_GC_MALLOC_THRESHOLD_MB")
                    .ok()
                    .and_then(|v| v.parse::<u32>().ok())
            }),
            config.enable_tuner,
        );
        if let Some(mb) = gc_malloc_threshold_mb {
            // SAFETY: `moz_runtime.cx()` is the live context of the runtime created above.
            unsafe {
                JS_SetGCParameter(
                    moz_runtime.cx(),
                    jsapi::JSGCParamKey::JSGC_MALLOC_THRESHOLD_BASE,
                    mb,
                );
            }
            tracing::debug!(
                gc_malloc_threshold_mb = mb,
                "Applied JSGC_MALLOC_THRESHOLD_BASE"
            );
        }
        let traps = JobQueueTraps {
            getHostDefinedData: Some(jq_get_host_defined_data),
            getHostDefinedGlobal: Some(jq_get_host_defined_global),
            runJobs: Some(jq_run_jobs),
            traceNonGCThingMicroTask: Some(jq_trace_non_gc_thing_microtask),
        };
        let job_queue = unsafe { CreateJobQueue(&traps) };
        unsafe { SetJobQueue(moz_runtime.cx_no_gc(), job_queue as *mut jsapi::JobQueue) };
        let runtime_id = runtime_state::alloc_runtime_id();
        let metrics_heap_limit = effective_heap_limit
            .map(|bytes| bytes as usize)
            .unwrap_or_else(|| kod_tuner::HeapGovernor::detect().recommended_max_old_space());
        runtime_state::register_runtime_tuner(runtime_id, config.enable_tuner, metrics_heap_limit);

        Ok(Self {
            runtime_id,
            moz_runtime: ManuallyDrop::new(moz_runtime),
            job_queue,
            config,
        })
    }

    pub fn execute_script(&mut self, source: &str, filename: &str) -> Result<JsResult, CoreError> {
        let _runtime_guard = runtime_state::CurrentRuntimeGuard::enter(self.runtime_id);
        let cx = self.moz_runtime.cx();
        let raw_cx = unsafe { cx.raw_cx() };
        let _worker_cx_guard = WorkerCxGuard::enter(raw_cx, self.runtime_id);
        unsafe {
            let _ = mozjs::rust::wrappers2::JS_AddInterruptCallback(
                cx,
                Some(worker_interrupt_callback),
            );
        }

        unsafe {
            let realm_options = RealmOptions::default();
            rooted!(in(raw_cx) let global = JS_NewGlobalObject(
                raw_cx,
                &SIMPLE_GLOBAL_CLASS,
                ptr::null_mut(),
                OnNewGlobalHookOption::FireOnNewGlobalHook,
                &*realm_options,
            ));

            if global.get().is_null() {
                return Err(CoreError::NullGlobal);
            }
            let _active_global_guard = ActiveGlobalGuard::enter(global.get());

            {
                let mut realm = AutoRealm::new_from_handle(cx, global.handle());
                bindings::register_native_bindings(&mut realm, global.handle(), raw_cx)?;
            }

            Self::eval_runtime_prelude(cx, global.handle(), raw_cx)?;

            let _promise_tracker_guard = PromiseTrackerGuard(raw_cx);
            jsapi::JS::SetPromiseRejectionTrackerCallback(
                raw_cx,
                Some(promise_rejection_tracker),
                ptr::null_mut(),
            );

            let _esm_cache_guard = esm::EsmCacheGuard::new();
            let rt = jsapi::JS_GetRuntime(raw_cx);
            jsapi::SetModuleLoadHook(rt, Some(esm::module_load_hook));
            jsapi::SetModuleMetadataHook(rt, Some(esm::module_metadata_hook));

            rooted!(in(raw_cx) let mut rval = UndefinedValue());
            rooted!(in(raw_cx) let mut esm_eval_promise_root = ptr::null_mut::<jsapi::JSObject>());

            worker::notify_online();

            let is_esm = Self::eval_entry_script(
                cx,
                global.handle(),
                source,
                filename,
                rval.handle_mut(),
                esm_eval_promise_root.handle_mut(),
            )?;

            if worker::is_worker_terminated() {
                jsapi::JS_ClearPendingException(raw_cx);
                return Ok(JsResult::Undefined);
            }

            Self::drive_event_loop(
                cx,
                global.handle(),
                raw_cx,
                self.runtime_id,
                self.config.enable_tuner,
            )?;

            if is_esm {
                let eval_ptr =
                    (!esm_eval_promise_root.get().is_null()).then_some(esm_eval_promise_root.get());
                if let Err(err) =
                    esm::finish_esm_evaluation(cx, global.handle(), eval_ptr, filename)
                {
                    check_requested_exit()?;
                    let detail = take_and_format_pending_exception(cx, global.handle())
                        .map(|ex| format!("{}\n{}", err, ex))
                        .unwrap_or_else(|| err.to_string());
                    eprintln!("{}", detail);
                    return Err(CoreError::ExecutionFailed(detail));
                }
            }

            Ok(Self::extract_js_result(rval.get()))
        }
    }

    unsafe fn eval_runtime_prelude(
        cx: &mut JSContext,
        global: mozjs::gc::HandleObject,
        raw_cx: *mut jsapi::JSContext,
    ) -> Result<(), CoreError> {
        for &(label, script) in &[
            ("<prelude>", bindings::PRELUDE_JS),
            ("<loader>", bindings::LOADER_JS),
        ] {
            rooted!(in(raw_cx) let mut rval = UndefinedValue());
            let opts = CompileOptionsWrapper::new(
                cx,
                CString::new(label).map_err(|e| CoreError::ExecutionFailed(e.to_string()))?,
                1,
            );
            if evaluate_script(cx, global, script, rval.handle_mut(), opts).is_err() {
                if worker::is_worker_terminated() {
                    jsapi::JS_ClearPendingException(raw_cx);
                    return Err(CoreError::ExecutionFailed("Worker terminated".to_string()));
                }
                let detail = take_and_format_pending_exception(cx, global)
                    .unwrap_or_else(|| "Runtime prelude evaluation failed".to_string());
                eprintln!("{}", detail);
                return Err(CoreError::EngineInit(format!(
                    "Runtime prelude failed: {}",
                    detail
                )));
            }
        }
        Ok(())
    }

    unsafe fn eval_entry_script(
        cx: &mut JSContext,
        global: mozjs::gc::HandleObject,
        source: &str,
        filename: &str,
        rval: mozjs::gc::MutableHandleValue,
        mut esm_eval_promise_root: mozjs::gc::MutableHandleObject,
    ) -> Result<bool, CoreError> {
        let clean_filename = esm::strip_esm_prefix(filename);
        let effective_source: std::borrow::Cow<'_, str> = if ts::is_typescript_file(clean_filename)
        {
            let (transpiled, map_opt) = ts::transpile_ts_with_map(source, clean_filename)
                .map_err(CoreError::ExecutionFailed)?;
            if let Some(map_json) = map_opt {
                ts::register_source_map(clean_filename, &map_json);
            }
            std::borrow::Cow::Owned(transpiled)
        } else {
            std::borrow::Cow::Borrowed(source)
        };

        let is_esm = esm::is_esm_entry_with_source(filename, &effective_source);
        if is_esm {
            match esm::start_esm_entry(cx, global, &effective_source, filename) {
                Ok(Some(ptr)) => esm_eval_promise_root.set(ptr),
                Ok(None) => {}
                Err(err) => {
                    check_requested_exit()?;
                    let detail = take_and_format_pending_exception(cx, global)
                        .map(|ex| format!("{}\n{}", err, ex))
                        .unwrap_or_else(|| err.to_string());
                    eprintln!("{}", detail);
                    return Err(CoreError::ExecutionFailed(detail));
                }
            }
            run_jobs_current_global(cx);
            check_microtask_and_rejections(cx, global)?;
            return Ok(true);
        }

        let c_filename =
            CString::new(filename).map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
        let options = CompileOptionsWrapper::new(cx, c_filename, 0);

        let abs_path =
            std::fs::canonicalize(filename).unwrap_or_else(|_| Path::new(filename).to_path_buf());
        let filename_str = abs_path.display().to_string();
        let dirname_str = abs_path
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| ".".to_string());

        let wrapped_source = format!(
            "(function() {{ const __filename = {:?}; const __dirname = {:?}; const module = {{ exports: {{}}, id: __filename, filename: __filename, path: __dirname, loaded: false, children: [] }}; const exports = module.exports; const localRequire = globalThis.createRequire ? globalThis.createRequire(__dirname, module) : globalThis.require; module.require = localRequire; if (typeof globalThis.__kod_set_main_module === 'function') globalThis.__kod_set_main_module(module); (function(exports, require, module, __filename, __dirname) {{\n{}\n  }})(exports, localRequire, module, __filename, __dirname); module.loaded = true; return module.exports; }})()",
            filename_str, dirname_str, effective_source
        );

        if evaluate_script(cx, global, &wrapped_source, rval, options).is_err() {
            check_requested_exit()?;
            if worker::is_worker_terminated() {
                return Ok(false);
            }
            let detail = take_and_format_pending_exception(cx, global)
                .unwrap_or_else(|| format!("Script evaluation failed in '{}'", filename));
            eprintln!("{}", detail);
            return Err(CoreError::ExecutionFailed(detail));
        }
        run_jobs_current_global(cx);
        check_requested_exit()?;
        if let Some(detail) = take_and_format_pending_exception(cx, global) {
            eprintln!("{}", detail);
            return Err(CoreError::ExecutionFailed(detail));
        }
        check_microtask_and_rejections(cx, global)?;
        Ok(false)
    }

    unsafe fn next_timer_deadline(
        cx: &mut JSContext,
        global: mozjs::gc::HandleObject,
        raw_cx: *mut jsapi::JSContext,
    ) -> Result<Option<Instant>, CoreError> {
        rooted!(in(raw_cx) let mut timer_rval = UndefinedValue());
        call_global_noargs_fn(
            cx,
            global,
            c"__kod_next_timer_offset_ms",
            "<timer_deadline_check>",
            timer_rval.handle_mut(),
        )?;
        let val = timer_rval.get();
        let offset_ms = if val.is_double() {
            val.to_double()
        } else if val.is_int32() {
            val.to_int32() as f64
        } else {
            return Ok(None);
        };
        if !offset_ms.is_finite() {
            return Ok(None);
        }
        let now = Instant::now();
        if offset_ms >= 0.0 {
            let wait_us = (offset_ms * 1000.0).min(86_400_000_000.0) as u64;
            Ok(Some(now + std::time::Duration::from_micros(wait_us)))
        } else {
            let overdue_us = ((-offset_ms) * 1000.0).min(86_400_000_000.0) as u64;
            Ok(now.checked_sub(std::time::Duration::from_micros(overdue_us)))
        }
    }

    unsafe fn drive_event_loop(
        cx: &mut JSContext,
        global: mozjs::gc::HandleObject,
        raw_cx: *mut jsapi::JSContext,
        runtime_id: runtime_state::RuntimeId,
        enable_tuner: bool,
    ) -> Result<(), CoreError> {
        let wakeup = runtime_state::register_wakeup(runtime_id);
        let tuner = runtime_state::runtime_tuner(runtime_id);
        let mut expected_timer_deadline = Self::next_timer_deadline(cx, global, raw_cx)?;
        let mut pending_wakeup_at: Option<Instant> = None;

        loop {
            // Measure real scheduling delay against timer deadlines / async wakeup signals
            // rather than synchronous JS step duration, and clear pending wakeup BEFORE running JS.
            let tick_now = Instant::now();
            let wakeup_signal_at = wakeup.take_pending().or(pending_wakeup_at.take());
            let wake_target = match (expected_timer_deadline.take(), wakeup_signal_at) {
                (Some(deadline), Some(sig)) => Some(deadline.min(sig)),
                (Some(deadline), None) => Some(deadline),
                (None, Some(sig)) => Some(sig),
                (None, None) => None,
            };
            let scheduling_delay = wake_target
                .map(|target| tick_now.saturating_duration_since(target))
                .unwrap_or(std::time::Duration::ZERO);
            if enable_tuner {
                tuner.supervisor.record_tick(scheduling_delay);
            }

            run_jobs_current_global(cx);
            check_microtask_and_rejections(cx, global)?;
            rooted!(in(raw_cx) let mut step_rval = UndefinedValue());
            call_global_noargs_fn(
                cx,
                global,
                c"__kod_step_event_loop",
                "<loop>",
                step_rval.handle_mut(),
            )?;
            run_jobs_current_global(cx);
            check_microtask_and_rejections(cx, global)?;

            // Recompute next delay AFTER draining microtasks/nextTicks so any timers or
            // close() calls scheduled inside Promises update the sleep deadline immediately.
            expected_timer_deadline = Self::next_timer_deadline(cx, global, raw_cx)?;
            call_global_noargs_fn(
                cx,
                global,
                c"__kod_next_delay_ms",
                "<delay_check>",
                step_rval.handle_mut(),
            )?;

            let val = step_rval.get();
            let delay_ms = if val.is_double() {
                val.to_double()
            } else if val.is_int32() {
                val.to_int32() as f64
            } else {
                -1.0
            };

            if delay_ms < 0.0 {
                rooted!(in(raw_cx) let mut has_work_rval = UndefinedValue());
                call_global_noargs_fn(
                    cx,
                    global,
                    c"__kod_has_pending_work",
                    "<work_check>",
                    has_work_rval.handle_mut(),
                )?;
                let has_more = has_work_rval.get().is_boolean() && has_work_rval.get().to_boolean();
                if !has_more {
                    break;
                }
                pending_wakeup_at = wakeup.wait_timeout(std::time::Duration::from_millis(5));
                continue;
            }

            if delay_ms > 0.0 {
                let wait_us = (delay_ms * 1000.0).ceil().clamp(100.0, 60_000_000.0) as u64;
                pending_wakeup_at = wakeup.wait_timeout(std::time::Duration::from_micros(wait_us));
            }
        }
        Ok(())
    }

    fn extract_js_result(val: JSVal) -> JsResult {
        if val.is_int32() {
            JsResult::Int32(val.to_int32())
        } else if val.is_double() {
            JsResult::Double(val.to_double())
        } else if val.is_boolean() {
            JsResult::Boolean(val.to_boolean())
        } else if val.is_null() {
            JsResult::Null
        } else if val.is_undefined() {
            JsResult::Undefined
        } else {
            JsResult::Other
        }
    }

    pub fn config(&self) -> &RuntimeConfig {
        &self.config
    }

    pub fn tuner_metrics(&self) -> kod_tuner::TunerMetrics {
        runtime_state::runtime_tuner(self.runtime_id)
            .supervisor
            .metrics()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_executes_cjs_script() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let res = rt
            .execute_script(
                "const path = require('node:path'); if (path.join('a', 'b') !== 'a/b') throw new Error('bad path');",
                "test_cjs.js",
            )
            .expect("CJS script should execute");
        assert!(matches!(res, JsResult::Other | JsResult::Undefined));
    }

    #[test]
    fn runtime_executes_esm_script() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let res = rt
            .execute_script(
                "import path from 'node:path'; if (path.join('a', 'b') !== 'a/b') throw new Error('esm fail');",
                "test_esm.mjs",
            )
            .expect("ESM script should execute");
        assert!(matches!(res, JsResult::Other | JsResult::Undefined));
    }

    #[cfg(feature = "sqlite")]
    #[test]
    fn runtime_executes_sqlite_esm_script() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let res = rt
            .execute_script(
                "import { Database } from 'node:sqlite'; const db = new Database(':memory:'); db.exec('CREATE TABLE t (x INT);'); db.prepare('INSERT INTO t VALUES (?)').run(42); const row = db.prepare('SELECT x FROM t').get(); if (row.x !== 42) throw new Error('sqlite fail'); db.close();",
                "test_sqlite.mjs",
            )
            .expect("sqlite ESM script should execute");
        assert!(matches!(res, JsResult::Other | JsResult::Undefined));
    }

    #[test]
    fn runtime_executes_typescript_script() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let res = rt
            .execute_script(
                "const add = (a: number, b: number): number => a + b; if (add(2, 3) !== 5) throw new Error('ts fail');",
                "test_ts.ts",
            )
            .expect("TS script should execute");
        assert!(matches!(res, JsResult::Other | JsResult::Undefined));
    }

    #[test]
    fn runtime_executes_typescript_decorators_with_metadata() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let script = r#"
            // Minimal Reflect.metadata so `emitDecoratorMetadata` output can be observed.
            const store = new Map();
            (Reflect as any).metadata = (k: string, v: unknown) => (t: any, key?: string) => {
                store.set(k + ':' + (key ?? ''), v);
            };
            const log: string[] = [];
            function Controller(path: string) { return (t: any) => { t.__path = path; log.push('class'); }; }
            function Get(path: string) { return (t: any, k: string, d: PropertyDescriptor) => { log.push('method:' + k + path); }; }
            function Inject(token: string) { return (t: any, k: string | undefined, i: number) => { log.push('param:' + i + token); }; }
            class Service {}
            @Controller('/cats')
            class CatsController {
                constructor(@Inject('svc') public svc: Service, public name: string) {}
                @Get('/list') list(): string { return 'ok'; }
            }
            if ((CatsController as any).__path !== '/cats') throw new Error('class decorator not applied');
            const order = log.join(',');
            if (order !== 'method:list/list,param:0svc,class') throw new Error('decorator order: ' + order);
            const types = store.get('design:paramtypes:') as unknown[];
            if (!types || types[0] !== Service || types[1] !== String) throw new Error('paramtypes metadata missing');
        "#;
        let res = rt
            .execute_script(script, "test_decorators.ts")
            .expect("decorated TS script should execute");
        assert!(matches!(res, JsResult::Other | JsResult::Undefined));
    }

    #[test]
    fn process_version_matches_cargo_pkg_version() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let expected_ver = env!("CARGO_PKG_VERSION");
        let script = format!(
            "module.exports = (process.version === 'v{}' && process.versions.kod === '{}' && process.versions.node === undefined);",
            expected_ver, expected_ver
        );
        let res = rt
            .execute_script(&script, "test_version.js")
            .expect("version script should execute");
        assert!(matches!(res, JsResult::Boolean(true)));
    }

    #[test]
    fn bench_globals_gated_behind_bench_feature() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let expected_type = if cfg!(feature = "bench") {
            "function"
        } else {
            "undefined"
        };
        let script = format!(
            "module.exports = (typeof __kod_bench_noop === '{0}' && typeof __kod_bench_add === '{0}');",
            expected_type
        );
        let res = rt
            .execute_script(&script, "test_bench_gate.js")
            .expect("bench gate script should execute");
        assert!(matches!(res, JsResult::Boolean(true)));
    }

    #[test]
    fn sync_throw_halts_before_event_loop_and_preserves_message() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let start = Instant::now();
        let err = rt
            .execute_script(
                "setTimeout(() => {}, 2000); throw new Error('boom_sync_test');",
                "test_sync_throw.js",
            )
            .unwrap_err();
        assert!(
            start.elapsed() < std::time::Duration::from_millis(1000),
            "event loop should not run after synchronous throw"
        );
        let msg = err.to_string();
        assert!(
            msg.contains("boom_sync_test"),
            "error message should preserve JS exception, got: {}",
            msg
        );
    }

    #[test]
    fn timer_throw_without_handler_fails_with_error() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let start = Instant::now();
        let err = rt
            .execute_script(
                "setTimeout(() => { throw new Error('boom_timer_test'); }, 1); setTimeout(() => {}, 2000);",
                "test_timer_throw.js",
            )
            .unwrap_err();
        assert!(
            start.elapsed() < std::time::Duration::from_millis(1000),
            "event loop should halt on uncaught timer error"
        );
        assert!(
            err.to_string().contains("boom_timer_test"),
            "unexpected error: {}",
            err
        );
    }

    #[test]
    fn timer_throw_handled_by_process_uncaught_exception() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let res = rt
            .execute_script(
                "let caught = ''; const onErr = (e) => { caught = e.message; }; process.on('uncaughtException', onErr); setTimeout(() => { throw new Error('handled_timer_boom'); }, 1); setTimeout(() => { process.removeListener('uncaughtException', onErr); if (caught !== 'handled_timer_boom') throw new Error('not caught'); }, 20); module.exports = true;",
                "test_timer_uncaught_handler.js",
            )
            .expect("handled uncaughtException in timer should allow script to finish");
        assert!(matches!(res, JsResult::Boolean(true)));
    }

    #[test]
    fn unhandled_promise_rejection_fails_with_error() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let err = rt
            .execute_script(
                "Promise.reject(new Error('boom_unhandled_rejection'));",
                "test_unhandled_rejection.js",
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("boom_unhandled_rejection"),
            "unexpected error: {}",
            err
        );
    }

    #[test]
    fn handled_promise_rejection_succeeds() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let res = rt
            .execute_script(
                "Promise.reject(new Error('caught_rejection')).catch(() => {}); module.exports = true;",
                "test_handled_rejection.js",
            )
            .expect("handled promise rejection should not fail");
        assert!(matches!(res, JsResult::Boolean(true)));
    }

    #[test]
    fn process_unhandled_rejection_listener_handles_rejection() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let res = rt
            .execute_script(
                "let seen = ''; process.on('unhandledRejection', (err) => { seen = err.message; }); Promise.reject(new Error('event_handled')); setTimeout(() => { process.removeAllListeners('unhandledRejection'); if (seen !== 'event_handled') throw new Error('missing'); }, 15); module.exports = true;",
                "test_unhandled_rejection_listener.js",
            )
            .expect("handled unhandledRejection event should not fail");
        assert!(matches!(res, JsResult::Boolean(true)));
    }

    #[test]
    fn event_loop_work_check_error_halts_with_error() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let err = rt
            .execute_script(
                "globalThis.__kod_has_pending_work = () => { throw new Error('work_check_boom'); };",
                "test_work_check_error.js",
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("work_check_boom"),
            "unexpected error: {}",
            err
        );
    }

    #[test]
    fn event_emitter_rethrows_listener_exceptions() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let err = rt
            .execute_script(
                "const { EventEmitter } = require('node:events'); const ee = new EventEmitter(); ee.on('data', () => { throw new Error('listener_boom'); }); ee.emit('data');",
                "test_events_rethrow.js",
            )
            .unwrap_err();
        assert!(
            err.to_string().contains("listener_boom"),
            "unexpected error: {}",
            err
        );
    }

    #[test]
    fn crypto_throws_when_native_bindings_missing() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let res = rt
            .execute_script(
                r#"
                const crypto = require('node:crypto');
                globalThis.__kod_crypto_hash_hex = undefined;
                globalThis.__kod_crypto_hash = undefined;
                globalThis.__kod_crypto_random_bytes = undefined;
                globalThis.__kod_crypto_random_uuid = undefined;
                let threwHash = false;
                try { crypto.createHash('sha256').update('abc').digest('hex'); } catch (_) { threwHash = true; }
                let threwBytes = false;
                try { crypto.randomBytes(16); } catch (_) { threwBytes = true; }
                let threwUuid = false;
                try { crypto.randomUUID(); } catch (_) { threwUuid = true; }
                module.exports = (threwHash && threwBytes && threwUuid);
                "#,
                "test_crypto_missing_binding.js",
            )
            .expect("test script runs");
        assert!(
            matches!(res, JsResult::Boolean(true)),
            "expected all crypto methods to throw on missing native bindings, got {:?}",
            res
        );
    }

    #[test]
    fn worker_and_parent_runtimes_isolate_http_net_dns_and_child_events() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let res = rt
            .execute_script(
                r#"
                const http = require('node:http');
                const net = require('node:net');
                const dns = require('node:dns');
                const { Worker } = require('node:worker_threads');

                let parentHits = 0;
                let workerReport = null;
                let workerDone = false;
                let parentDone = false;

                const parentSrv = http.createServer((req, res) => {
                  parentHits += 1;
                  res.end('from-parent:' + req.url);
                });

                parentSrv.listen(0, '127.0.0.1', () => {
                  const pAddr = parentSrv.address();
                  let parentSelfReply = '';
                  http.get('http://127.0.0.1:' + pAddr.port + '/self', (pres) => {
                    pres.on('data', (c) => { parentSelfReply += c; });
                  });
                  const w = new Worker(`
                    const http = require('node:http');
                    const dns = require('node:dns');
                    const { exec } = require('node:child_process');
                    const { parentPort, workerData } = require('node:worker_threads');

                    const workerSrv = http.createServer((req, res) => {
                      res.end('from-worker:' + req.url);
                    });
                    workerSrv.listen(0, '127.0.0.1', () => {
                      const wAddr = workerSrv.address();
                      http.get('http://127.0.0.1:' + wAddr.port + '/w', (res1) => {
                        let b1 = '';
                        res1.on('data', (c) => { b1 += c; });
                        res1.on('end', () => {
                          http.get('http://127.0.0.1:' + workerData.parentPort + '/p', (res2) => {
                            let b2 = '';
                            res2.on('data', (c) => { b2 += c; });
                            res2.on('end', () => {
                              dns.lookup('localhost', (err, addr) => {
                                if (err) throw err;
                                exec('echo ok-child', (e2, stdout) => {
                                  if (e2) throw e2;
                                  workerSrv.close();
                                  parentPort.postMessage({
                                    b1,
                                    b2,
                                    addr,
                                    stdout: String(stdout).trim(),
                                  });
                                });
                              });
                            });
                          });
                        });
                      });
                    });
                  `, { eval: true, workerData: { parentPort: pAddr.port } });

                  w.on('message', (msg) => {
                    workerReport = msg;
                  });
                  w.on('exit', (code) => {
                    parentSrv.close();
                    clearInterval(timer);
                    if (code !== 0) throw new Error('worker exited with ' + code);
                    if (
                      !workerReport ||
                      workerReport.b1 !== 'from-worker:/w' ||
                      workerReport.b2 !== 'from-parent:/p' ||
                      parentHits !== 2 ||
                      parentSelfReply !== 'from-parent:/self' ||
                      typeof workerReport.addr !== 'string' ||
                      workerReport.stdout !== 'ok-child'
                    ) {
                      throw new Error('isolation failed: ' + JSON.stringify({ workerReport, parentHits, parentSelfReply }));
                    }
                    parentDone = true;
                  });
                });

                const timer = setInterval(() => {
                  if (parentDone) clearInterval(timer);
                }, 10);
                "#,
                "test_worker_io_isolation.js",
            )
            .expect("worker + parent concurrent IO script should finish cleanly");
        assert!(matches!(res, JsResult::Other | JsResult::Undefined));
    }

    #[test]
    fn reactor_wakeup_avoids_idle_polling_when_waiting_for_io() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        let start = Instant::now();
        let res = rt
            .execute_script(
                r#"
                const http = require('node:http');
                let ticks = 0;
                const origStep = globalThis.__kod_step_event_loop;
                globalThis.__kod_step_event_loop = () => {
                  ticks += 1;
                  return origStep();
                };
                const srv = http.createServer((req, res) => {
                  res.end('ok');
                  srv.close();
                  if (ticks > 10) {
                    throw new Error('too many polling ticks while idle: ' + ticks);
                  }
                });
                srv.listen(0, '127.0.0.1', () => {
                  const addr = srv.address();
                  setTimeout(() => {
                    http.get('http://127.0.0.1:' + addr.port + '/', (r) => {
                      r.resume();
                    });
                  }, 120);
                });
                "#,
                "test_reactor_idle_ticks.js",
            )
            .expect("reactor idle script should finish");
        assert!(matches!(res, JsResult::Other | JsResult::Undefined));
        // Total duration ~120ms; without 5ms polling, tick count stays small instead of ~24+ timer polls.
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn js_engine_is_initialized_once_across_runtime_drop_and_parallel_creation() {
        for i in 0..3 {
            let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new sequential");
            let res = rt
                .execute_script(&format!("module.exports = 10 + {};", i), "seq_engine.js")
                .expect("sequential runtime runs");
            assert!(matches!(res, JsResult::Int32(n) if n == 10 + i));
            drop(rt);
        }

        let handles: Vec<_> = (0..4)
            .map(|i| {
                std::thread::spawn(move || {
                    let mut rt =
                        Runtime::new(RuntimeConfig::default()).expect("Runtime::new parallel");
                    let res = rt
                        .execute_script(&format!("module.exports = 20 + {};", i), "par_engine.js")
                        .expect("parallel runtime runs");
                    assert!(matches!(res, JsResult::Int32(n) if n == 20 + i));
                })
            })
            .collect();
        for h in handles {
            h.join().expect("parallel runtime thread joined");
        }

        assert_eq!(JS_ENGINE_INIT_COUNT.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn heap_governor_and_runtime_config_apply_jsgc_max_bytes() {
        use mozjs::rust::wrappers2::JS_GetGCParameter;

        let explicit_limit = 64 * 1024 * 1024usize;
        let mut rt_explicit = Runtime::new(RuntimeConfig {
            max_heap_bytes: Some(explicit_limit),
            enable_tuner: false,
            ..RuntimeConfig::default()
        })
        .expect("Runtime::new with explicit max_heap_bytes");
        let got_explicit = unsafe {
            JS_GetGCParameter(
                rt_explicit.moz_runtime.cx(),
                jsapi::JSGCParamKey::JSGC_MAX_BYTES,
            )
        };
        assert_eq!(got_explicit, explicit_limit as u32);
        drop(rt_explicit);

        let mut rt_tuned = Runtime::new(RuntimeConfig::default()).expect("Runtime::new tuned");
        let got_tuned = unsafe {
            JS_GetGCParameter(
                rt_tuned.moz_runtime.cx(),
                jsapi::JSGCParamKey::JSGC_MAX_BYTES,
            )
        };
        let expected_tuned = kod_tuner::HeapGovernor::detect()
            .effective_max_heap_bytes(None, true)
            .expect("tuned runtime must compute JSGC_MAX_BYTES");
        assert_eq!(got_tuned, expected_tuned);
    }

    #[test]
    fn gc_malloc_threshold_is_applied_per_policy() {
        use mozjs::rust::wrappers2::JS_GetGCParameter;
        let read = |cfg: RuntimeConfig| {
            let mut rt = Runtime::new(cfg).expect("Runtime::new");
            unsafe {
                JS_GetGCParameter(
                    rt.moz_runtime.cx(),
                    jsapi::JSGCParamKey::JSGC_MALLOC_THRESHOLD_BASE,
                )
            }
        };
        // Tuner on (default): lean default.
        assert_eq!(
            read(RuntimeConfig::default()),
            kod_tuner::DEFAULT_GC_MALLOC_THRESHOLD_MB
        );
        // Explicit value wins even with the tuner off.
        assert_eq!(
            read(RuntimeConfig {
                gc_malloc_threshold_mb: Some(16),
                enable_tuner: false,
                ..RuntimeConfig::default()
            }),
            16
        );
        // Tuner off, no explicit value: engine default is left untouched.
        assert_ne!(
            read(RuntimeConfig {
                enable_tuner: false,
                ..RuntimeConfig::default()
            }),
            kod_tuner::DEFAULT_GC_MALLOC_THRESHOLD_MB
        );
    }

    #[test]
    fn event_loop_lag_measures_scheduling_delay_instead_of_step_duration() {
        // 1. Standalone slow synchronous step with no overdue timer/event should NOT inflate lag.
        let mut rt_sync = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        rt_sync
            .execute_script(
                r#"
                setTimeout(() => {
                  const start = Date.now();
                  while (Date.now() - start < 90) {}
                }, 0);
                "#,
                "test_lag_no_overdue.js",
            )
            .expect("sync step script runs");
        let sync_lag_ms = rt_sync.tuner_metrics().event_loop_lag_ms;
        assert!(
            sync_lag_ms < 15.0,
            "synchronous step without overdue events should have low scheduling lag, got {} ms",
            sync_lag_ms
        );
        drop(rt_sync);

        // 2. Blocking a pending 10ms timer by ~120ms creates real scheduling delay (~110ms -> EMA >= 15ms).
        let mut rt_overdue = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        rt_overdue
            .execute_script(
                r#"
                setTimeout(() => {}, 10);
                setTimeout(() => {
                  const start = Date.now();
                  while (Date.now() - start < 120) {}
                }, 0);
                "#,
                "test_lag_overdue.js",
            )
            .expect("overdue timer script runs");
        let overdue_lag_ms = rt_overdue.tuner_metrics().event_loop_lag_ms;
        assert!(
            overdue_lag_ms >= 15.0,
            "overdue timer scheduling delay should register in EMA lag, got {} ms",
            overdue_lag_ms
        );
    }

    #[test]
    fn worker_and_parent_tuner_metrics_stay_isolated() {
        let mut rt = Runtime::new(RuntimeConfig::default()).expect("Runtime::new");
        rt.execute_script(
            r#"
            const { Worker } = require('node:worker_threads');
            const w = new Worker(`
              let n = 0;
              const t = setInterval(() => {
                n += 1;
                if (n >= 15) clearInterval(t);
              }, 2);
            `, { eval: true });
            w.on('exit', () => {
              const m = process.tuner.getMetrics();
              if (m.event_loop_ticks > 8) {
                throw new Error('worker ticks leaked into parent tuner: ' + m.event_loop_ticks);
              }
            });
            "#,
            "test_worker_tuner_isolation.js",
        )
        .expect("worker tuner isolation script succeeds");
        let parent_metrics = rt.tuner_metrics();
        assert!(
            parent_metrics.event_loop_ticks <= 8,
            "parent event loop ticks should remain small & isolated, got {}",
            parent_metrics.event_loop_ticks
        );
    }
}
