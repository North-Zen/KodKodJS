//! KodKodJS Core Runtime
//!
//! Provides SpiderMonkey isolate lifecycle management, JS execution context,
//! and event loop abstractions via `mozjs`.

use mozjs::context::JSContext;
use mozjs::conversions::{jsstr_to_string, ToJSValConvertible};
use mozjs::gc::RootedTraceableBox;
use mozjs::glue::{CreateJobQueue, DeleteJobQueue, JobQueueTraps, RustJobQueue};
use mozjs::jsapi::{
    self, CurrentGlobalOrNull, GetExecutionGlobalFromJSMicroTask, HandleValueArray, Heap, JSTracer,
    JS_CallArgsFromVp, JS_ClearPendingException, JS_GetFunctionObject, JS_GetProperty,
    JS_NewGlobalObject, JS_SetProperty, MaybeGetHostDefinedDataFromJSMicroTask,
    MutableHandleObject, OnNewGlobalHookOption, ToMaybeWrappedJSMicroTask,
};
use mozjs::jsval::{
    BooleanValue, DoubleValue, Int32Value, JSVal, NullValue, ObjectValue, UndefinedValue,
};
use mozjs::realm::AutoRealm;
use mozjs::rooted;
use mozjs::rust::wrappers2::{
    Call, HasAnyMicroTasks, JS_DefineFunction, JS_DequeueNextMicroTask, JS_GetPendingException,
    JS_IsExceptionPending, JobQueueIsEmpty, NewFunctionWithReserved, RunJSMicroTask, RunJobs,
    SetJobQueue, ToStringSlow,
};
use mozjs::rust::{
    evaluate_script, CompileOptionsWrapper, JSEngine, RealmOptions, Runtime as MozRuntime,
    SIMPLE_GLOBAL_CLASS,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::CString;
use std::mem::ManuallyDrop;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
use thiserror::Error;

use md5::Md5;
use rand::RngCore;
use sha2::{Digest, Sha256, Sha384, Sha512};
use uuid::Uuid;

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
pub mod pkg;
pub mod resolver;
pub mod sqlite;
pub mod tls;
pub mod ts;
pub mod worker;
pub mod ws;
pub mod zlib;

const PATH_JS: &str = include_str!("../../../js/path.js");
const EVENTS_JS: &str = include_str!("../../../js/events.js");
const FS_JS: &str = include_str!("../../../js/fs.js");
const BUFFER_JS: &str = include_str!("../../../js/buffer.js");
const UTIL_JS: &str = include_str!("../../../js/util.js");
const OS_JS: &str = include_str!("../../../js/os.js");
const HTTP_JS: &str = include_str!("../../../js/http.js");
const HTTPS_JS: &str = include_str!("../../../js/https.js");
const CRYPTO_JS: &str = include_str!("../../../js/crypto.js");
const ZLIB_JS: &str = include_str!("../../../js/zlib.js");
const NET_JS: &str = include_str!("../../../js/net.js");
const DGRAM_JS: &str = include_str!("../../../js/dgram.js");
const TLS_JS: &str = include_str!("../../../js/tls.js");
const STREAM_JS: &str = include_str!("../../../js/stream.js");
const DNS_JS: &str = include_str!("../../../js/dns.js");
const URL_JS: &str = include_str!("../../../js/url.js");
const STRING_DECODER_JS: &str = include_str!("../../../js/string_decoder.js");
const QUERYSTRING_JS: &str = include_str!("../../../js/querystring.js");
const TTY_JS: &str = include_str!("../../../js/tty.js");
const ASSERT_JS: &str = include_str!("../../../js/assert.js");
const DIAGNOSTICS_CHANNEL_JS: &str = include_str!("../../../js/diagnostics_channel.js");
const CHILD_PROCESS_JS: &str = include_str!("../../../js/child_process.js");
const ASYNC_HOOKS_JS: &str = include_str!("../../../js/async_hooks.js");
const TEST_RUNNER_JS: &str = include_str!("../../../js/test_runner.js");
const WEB_JS: &str = include_str!("../../../js/web.js");
const STREAMS_WEB_JS: &str = include_str!("../../../js/streams_web.js");
const WEBSOCKET_JS: &str = include_str!("../../../js/websocket.js");
const WORKER_THREADS_JS: &str = include_str!("../../../js/worker_threads.js");
const SQLITE_JS: &str = include_str!("../../../js/sqlite.js");
const PERF_HOOKS_JS: &str = include_str!("../../../js/perf_hooks.js");
const READLINE_JS: &str = include_str!("../../../js/readline.js");
const VM_JS: &str = include_str!("../../../js/vm.js");
const CLUSTER_JS: &str = include_str!("../../../js/cluster.js");
const HTTP2_JS: &str = include_str!("../../../js/http2.js");
const LOADER_JS: &str = include_str!("../../../js/loader.js");

#[derive(Error, Debug)]
pub enum CoreError {
    #[error("JS execution error: {0}")]
    ExecutionFailed(String),

    #[error("Engine initialization error: {0}")]
    EngineInit(String),

    #[error("Null global object")]
    NullGlobal,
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
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            max_heap_bytes: None,
            enable_jit: true,
            enable_tuner: true,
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
    moz_runtime: ManuallyDrop<MozRuntime>,
    job_queue: *mut RustJobQueue,
    _engine: Arc<SyncJsEngine>,
    config: RuntimeConfig,
}

struct SyncJsEngine(JSEngine);
unsafe impl Send for SyncJsEngine {}
unsafe impl Sync for SyncJsEngine {}

static SHARED_JS_ENGINE: Mutex<Option<Arc<SyncJsEngine>>> = Mutex::new(None);

fn get_shared_engine() -> Result<Arc<SyncJsEngine>, CoreError> {
    let mut guard = SHARED_JS_ENGINE.lock().unwrap();
    if let Some(arc) = guard.as_ref() {
        return Ok(Arc::clone(arc));
    }
    let engine = JSEngine::init().map_err(|_| {
        CoreError::EngineInit("Failed to initialize SpiderMonkey JSEngine".to_string())
    })?;
    let arc = Arc::new(SyncJsEngine(engine));
    *guard = Some(Arc::clone(&arc));
    Ok(arc)
}

impl Drop for Runtime {
    fn drop(&mut self) {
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

unsafe fn eval_internal_step(
    cx: &mut JSContext,
    global: mozjs::gc::HandleObject,
    source: &str,
    label: &str,
    rval: mozjs::gc::MutableHandleValue,
) -> Result<(), CoreError> {
    let name = CString::new(label).map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
    let opts = CompileOptionsWrapper::new(cx, name, 1);
    if evaluate_script(cx, global, source, rval, opts).is_err() {
        let detail = take_and_format_pending_exception(cx, global)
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

unsafe fn set_string_rval(cx: *mut jsapi::JSContext, vp: *mut JSVal, s: &str) {
    if let Some(cx_non_null) = NonNull::new(cx) {
        let mut cx_wrapped = JSContext::from_ptr(cx_non_null);
        rooted!(in(cx) let mut rval = UndefinedValue());
        s.to_jsval(&mut cx_wrapped, rval.handle_mut());
        *vp = rval.get();
    } else {
        *vp = UndefinedValue();
    }
}

unsafe fn js_val_to_bytes(cx: *mut jsapi::JSContext, val: JSVal) -> Vec<u8> {
    if val.is_string() {
        if let (Some(cx_non_null), Some(nn)) = (NonNull::new(cx), NonNull::new(val.to_string())) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            return jsstr_to_string(&cx_wrapped, nn).into_bytes();
        }
        return Vec::new();
    }
    if val.is_object() {
        let obj = val.to_object();
        if jsapi::JS_IsArrayBufferViewObject(obj)
            && jsapi::JS::EnsureNonInlineArrayBufferOrView(cx, obj)
        {
            let mut len = 0usize;
            let mut is_shared = false;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            jsapi::js::GetArrayBufferViewLengthAndData(obj, &mut len, &mut is_shared, &mut ptr);
            if !ptr.is_null() && len > 0 {
                return std::slice::from_raw_parts(ptr, len).to_vec();
            }
            return Vec::new();
        }
        if jsapi::JS::IsArrayBufferObject(obj)
            && jsapi::JS::EnsureNonInlineArrayBufferOrView(cx, obj)
        {
            let mut len = 0usize;
            let mut is_shared = false;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            jsapi::JS::GetArrayBufferLengthAndData(obj, &mut len, &mut is_shared, &mut ptr);
            if !ptr.is_null() && len > 0 {
                return std::slice::from_raw_parts(ptr, len).to_vec();
            }
            return Vec::new();
        }
    }
    if val.is_int32() {
        return format!("{}", val.to_int32()).into_bytes();
    }
    Vec::new()
}

unsafe fn bytes_to_uint8array(cx: *mut jsapi::JSContext, bytes: &[u8]) -> Option<JSVal> {
    let ta = jsapi::JS_NewUint8Array(cx, bytes.len());
    if ta.is_null() {
        return None;
    }
    if !bytes.is_empty() {
        if !jsapi::JS::EnsureNonInlineArrayBufferOrView(cx, ta) {
            return None;
        }
        let mut len = 0usize;
        let mut is_shared = false;
        let mut dst: *mut u8 = std::ptr::null_mut();
        jsapi::js::GetArrayBufferViewLengthAndData(ta, &mut len, &mut is_shared, &mut dst);
        if !dst.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len().min(len));
        }
    }
    Some(ObjectValue(ta))
}

unsafe fn js_arg_string(cx: *mut jsapi::JSContext, val: JSVal) -> Option<String> {
    if !val.is_string() {
        return None;
    }
    let cx_non_null = NonNull::new(cx)?;
    let nn = NonNull::new(val.to_string())?;
    let cx_wrapped = JSContext::from_ptr(cx_non_null);
    Some(jsstr_to_string(&cx_wrapped, nn))
}

unsafe fn js_arg_opt_u64(val: JSVal) -> Option<u64> {
    if val.is_null_or_undefined() {
        None
    } else if val.is_int32() {
        let i = val.to_int32();
        (i >= 0).then_some(i as u64)
    } else if val.is_double() {
        let d = val.to_double();
        (d.is_finite() && d >= 0.0).then_some(d as u64)
    } else {
        None
    }
}

unsafe extern "C" fn native_read_file_sync(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        let is_binary = if args.argc_ >= 2 {
            let b_arg = *args.argv_.add(1);
            b_arg.is_boolean() && b_arg.to_boolean()
        } else {
            false
        };

        if let Some(path) = js_arg_string(cx, arg) {
            if is_binary {
                if let Ok(bytes) = std::fs::read(&path) {
                    if let Some(jsval) = bytes_to_uint8array(cx, &bytes) {
                        *vp = jsval;
                        return true;
                    }
                }
            } else if let Ok(bytes) = std::fs::read(&path) {
                let text = String::from_utf8_lossy(&bytes);
                set_string_rval(cx, vp, &text);
                return true;
            }
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_write_file_sync(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        let path_arg = *args.argv_.add(0);
        let data_arg = *args.argv_.add(1);
        if let Some(path) = js_arg_string(cx, path_arg) {
            let bytes = js_val_to_bytes(cx, data_arg);
            *vp = BooleanValue(std::fs::write(&path, &bytes).is_ok());
            return true;
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_stat_sync(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let path_arg = *args.argv_.add(0);
        if path_arg.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let path =
                    jsstr_to_string(&cx_wrapped, NonNull::new(path_arg.to_string()).unwrap());
                if let Ok(meta) = std::fs::metadata(&path) {
                    let is_file = meta.is_file();
                    let is_dir = meta.is_dir();
                    let size = meta.len();
                    let json = format!(
                        r#"{{"isFile":{},"isDirectory":{},"size":{}}}"#,
                        is_file, is_dir, size
                    );
                    set_string_rval(cx, vp, &json);
                    return true;
                }
            }
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_file_exists(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        if arg.is_string() {
            let jsstr = arg.to_string();
            if let Some(non_null) = NonNull::new(jsstr) {
                if let Some(cx_non_null) = NonNull::new(cx) {
                    let cx_wrapped = JSContext::from_ptr(cx_non_null);
                    let path = jsstr_to_string(&cx_wrapped, non_null);
                    let exists = Path::new(&path).exists();
                    *vp = BooleanValue(exists);
                    return true;
                }
            }
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_resolve_module(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        let base_dir = js_arg_string(cx, *args.argv_.add(0)).unwrap_or_default();
        let specifier = js_arg_string(cx, *args.argv_.add(1)).unwrap_or_default();
        let search_paths: Option<Vec<String>> = if args.argc_ >= 3 {
            js_arg_string(cx, *args.argv_.add(2)).and_then(|s| serde_json::from_str(&s).ok())
        } else {
            None
        };
        if let Some(resolved) = resolver::resolve_with_search_paths(
            Path::new(&base_dir),
            &specifier,
            search_paths.as_deref(),
            resolver::ResolveMode::Cjs,
            false,
        ) {
            let s = resolved.to_string_lossy();
            set_string_rval(cx, vp, &s);
            return true;
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_mkdir_sync(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        let recursive = if args.argc_ >= 2 {
            let opt = *args.argv_.add(1);
            opt.is_boolean() && opt.to_boolean()
        } else {
            false
        };
        if arg.is_string() {
            if let (Some(non_null), Some(cx_non_null)) =
                (NonNull::new(arg.to_string()), NonNull::new(cx))
            {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let path = jsstr_to_string(&cx_wrapped, non_null);
                let res = if recursive {
                    std::fs::create_dir_all(&path)
                } else {
                    std::fs::create_dir(&path)
                };
                *vp = BooleanValue(res.is_ok());
                return true;
            }
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_rm_sync(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        let recursive = if args.argc_ >= 2 {
            let opt = *args.argv_.add(1);
            opt.is_boolean() && opt.to_boolean()
        } else {
            false
        };
        let force = if args.argc_ >= 3 {
            let opt = *args.argv_.add(2);
            opt.is_boolean() && opt.to_boolean()
        } else {
            false
        };
        if arg.is_string() {
            if let (Some(non_null), Some(cx_non_null)) =
                (NonNull::new(arg.to_string()), NonNull::new(cx))
            {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let path = jsstr_to_string(&cx_wrapped, non_null);
                let p = Path::new(&path);
                if !p.exists() {
                    *vp = BooleanValue(force);
                    return true;
                }
                let res = if p.is_dir() {
                    if recursive {
                        std::fs::remove_dir_all(p)
                    } else {
                        std::fs::remove_dir(p)
                    }
                } else {
                    std::fs::remove_file(p)
                };
                *vp = BooleanValue(res.is_ok() || force);
                return true;
            }
        }
    }
    *vp = BooleanValue(false);
    true
}

fn fs_err_json(err: std::io::Error) -> String {
    let code = if err.to_string().starts_with("EBADF") {
        "EBADF"
    } else {
        fs::io_error_to_code(&err)
    };
    serde_json::json!({
        "ok": false,
        "errCode": code,
        "errMessage": err.to_string(),
    })
    .to_string()
}

unsafe extern "C" fn native_fs_sync(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let op = if args.argc_ >= 1 {
        js_arg_string(cx, *args.argv_.add(0)).unwrap_or_default()
    } else {
        String::new()
    };
    let a1 = if args.argc_ >= 2 {
        *args.argv_.add(1)
    } else {
        UndefinedValue()
    };
    let a2 = if args.argc_ >= 3 {
        *args.argv_.add(2)
    } else {
        UndefinedValue()
    };
    let a3 = if args.argc_ >= 4 {
        *args.argv_.add(3)
    } else {
        UndefinedValue()
    };

    let json = match op.as_str() {
        "appendFile" => {
            let path = js_arg_string(cx, a1).unwrap_or_default();
            let bytes = js_val_to_bytes(cx, a2);
            match fs::append_file_sync(&path, &bytes) {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        "writeFile" => {
            let path = js_arg_string(cx, a1).unwrap_or_default();
            let bytes = js_val_to_bytes(cx, a2);
            match std::fs::write(&path, &bytes) {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        "readdir" => {
            let path = js_arg_string(cx, a1).unwrap_or_default();
            match fs::readdir_sync(&path) {
                Ok(entries) => serde_json::json!({ "ok": true, "entries": entries }).to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        "unlink" => {
            let path = js_arg_string(cx, a1).unwrap_or_default();
            match std::fs::remove_file(&path) {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        "rmdir" => {
            let path = js_arg_string(cx, a1).unwrap_or_default();
            match std::fs::remove_dir(&path) {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        "rename" => {
            let old_p = js_arg_string(cx, a1).unwrap_or_default();
            let new_p = js_arg_string(cx, a2).unwrap_or_default();
            match std::fs::rename(&old_p, &new_p) {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        "stat" | "lstat" => {
            let path = js_arg_string(cx, a1).unwrap_or_default();
            match fs::stat_sync(&path, op == "stat") {
                Ok(st) => serde_json::json!({ "ok": true, "stat": st }).to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        "mkdir" => {
            let path = js_arg_string(cx, a1).unwrap_or_default();
            let recursive = a2.is_boolean() && a2.to_boolean();
            let res = if recursive {
                std::fs::create_dir_all(&path)
            } else {
                std::fs::create_dir(&path)
            };
            match res {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        "rm" => {
            let path = js_arg_string(cx, a1).unwrap_or_default();
            let recursive = a2.is_boolean() && a2.to_boolean();
            let force = a3.is_boolean() && a3.to_boolean();
            match fs::rm_sync(&path, recursive, force) {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        "open" => {
            let path = js_arg_string(cx, a1).unwrap_or_default();
            let flags = js_arg_string(cx, a2).unwrap_or_else(|| "r".to_string());
            match fs::open_sync(&path, &flags) {
                Ok(fd) => serde_json::json!({ "ok": true, "fd": fd }).to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        "close" => {
            let fd = if a1.is_int32() { a1.to_int32() } else { -1 };
            match fs::close_sync(fd) {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        "fstat" => {
            let fd = if a1.is_int32() { a1.to_int32() } else { -1 };
            match fs::fstat_sync(fd) {
                Ok(st) => serde_json::json!({ "ok": true, "stat": st }).to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        "write_fd" => {
            let fd = if a1.is_int32() { a1.to_int32() } else { -1 };
            let bytes = js_val_to_bytes(cx, a2);
            let pos = js_arg_opt_u64(a3);
            match fs::write_fd_sync(fd, &bytes, pos) {
                Ok(n) => serde_json::json!({ "ok": true, "bytesCount": n }).to_string(),
                Err(e) => fs_err_json(e),
            }
        }
        _ => serde_json::json!({
            "ok": false,
            "errCode": "EINVAL",
            "errMessage": format!("Unsupported fs sync op: {op}"),
        })
        .to_string(),
    };
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_fs_read_fd_sync(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let fd = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32()
    } else {
        -1
    };
    let len = if args.argc_ >= 2 {
        js_arg_opt_u64(*args.argv_.add(1)).unwrap_or(0) as usize
    } else {
        0
    };
    let pos = if args.argc_ >= 3 {
        js_arg_opt_u64(*args.argv_.add(2))
    } else {
        None
    };
    match fs::read_fd_sync(fd, len, pos) {
        Ok(bytes) => {
            if let Some(jsval) = bytes_to_uint8array(cx, &bytes) {
                *vp = jsval;
                return true;
            }
            set_string_rval(
                cx,
                vp,
                r#"{"ok":false,"errCode":"ENOMEM","errMessage":"Allocation failed"}"#,
            );
        }
        Err(e) => {
            set_string_rval(cx, vp, &fs_err_json(e));
        }
    }
    true
}

unsafe extern "C" fn native_fs_async(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let op_name = if args.argc_ >= 1 {
        js_arg_string(cx, *args.argv_.add(0)).unwrap_or_default()
    } else {
        String::new()
    };
    let a1 = if args.argc_ >= 2 {
        *args.argv_.add(1)
    } else {
        UndefinedValue()
    };
    let a2 = if args.argc_ >= 3 {
        *args.argv_.add(2)
    } else {
        UndefinedValue()
    };
    let a3 = if args.argc_ >= 4 {
        *args.argv_.add(3)
    } else {
        UndefinedValue()
    };

    let fs_op = match op_name.as_str() {
        "readFile" => fs::FsOp::ReadFile {
            path: js_arg_string(cx, a1).unwrap_or_default(),
            utf8: a2.is_boolean() && a2.to_boolean(),
        },
        "writeFile" => fs::FsOp::WriteFile {
            path: js_arg_string(cx, a1).unwrap_or_default(),
            bytes: js_val_to_bytes(cx, a2),
        },
        "appendFile" => fs::FsOp::AppendFile {
            path: js_arg_string(cx, a1).unwrap_or_default(),
            bytes: js_val_to_bytes(cx, a2),
        },
        "stat" => fs::FsOp::Stat {
            path: js_arg_string(cx, a1).unwrap_or_default(),
            follow_symlinks: true,
        },
        "lstat" => fs::FsOp::Stat {
            path: js_arg_string(cx, a1).unwrap_or_default(),
            follow_symlinks: false,
        },
        "fstat" => fs::FsOp::Fstat {
            fd: if a1.is_int32() { a1.to_int32() } else { -1 },
        },
        "readdir" => fs::FsOp::Readdir {
            path: js_arg_string(cx, a1).unwrap_or_default(),
        },
        "mkdir" => fs::FsOp::Mkdir {
            path: js_arg_string(cx, a1).unwrap_or_default(),
            recursive: a2.is_boolean() && a2.to_boolean(),
        },
        "rm" => fs::FsOp::Rm {
            path: js_arg_string(cx, a1).unwrap_or_default(),
            recursive: a2.is_boolean() && a2.to_boolean(),
            force: a3.is_boolean() && a3.to_boolean(),
        },
        "rmdir" => fs::FsOp::Rmdir {
            path: js_arg_string(cx, a1).unwrap_or_default(),
        },
        "unlink" => fs::FsOp::Unlink {
            path: js_arg_string(cx, a1).unwrap_or_default(),
        },
        "rename" => fs::FsOp::Rename {
            old_path: js_arg_string(cx, a1).unwrap_or_default(),
            new_path: js_arg_string(cx, a2).unwrap_or_default(),
        },
        "open" => fs::FsOp::Open {
            path: js_arg_string(cx, a1).unwrap_or_default(),
            flags: js_arg_string(cx, a2).unwrap_or_else(|| "r".to_string()),
        },
        "close" => fs::FsOp::Close {
            fd: if a1.is_int32() { a1.to_int32() } else { -1 },
        },
        "read_fd" => fs::FsOp::ReadFd {
            fd: if a1.is_int32() { a1.to_int32() } else { -1 },
            len: js_arg_opt_u64(a2).unwrap_or(0) as usize,
            position: js_arg_opt_u64(a3),
        },
        "write_fd" => fs::FsOp::WriteFd {
            fd: if a1.is_int32() { a1.to_int32() } else { -1 },
            bytes: js_val_to_bytes(cx, a2),
            position: js_arg_opt_u64(a3),
        },
        _ => {
            *vp = DoubleValue(0.0);
            return true;
        }
    };

    let req_id = fs::enqueue_op(cx as usize, fs_op);
    *vp = DoubleValue(req_id as f64);
    true
}

unsafe extern "C" fn native_fs_poll_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let events = fs::poll_events_for_cx(cx as usize);
    let json = serde_json::to_string(&events).unwrap_or_else(|_| "[]".to_string());
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_fs_take_bytes(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let req_id = if args.argc_ >= 1 {
        js_arg_opt_u64(*args.argv_.add(0)).unwrap_or(0)
    } else {
        0
    };
    if let Some(bytes) = fs::take_bytes(req_id) {
        if let Some(jsval) = bytes_to_uint8array(cx, &bytes) {
            *vp = jsval;
            return true;
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_fs_has_pending(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    *vp = BooleanValue(fs::has_pending_for_cx(cx as usize));
    true
}

unsafe extern "C" fn native_cwd(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let cwd = std::env::current_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| ".".to_string());
    set_string_rval(cx, vp, &cwd);
    true
}

unsafe extern "C" fn native_pid(
    _cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let pid = std::process::id() as i32;
    let args = JS_CallArgsFromVp(0, vp);
    args.rval().set(mozjs::jsval::Int32Value(pid));
    true
}

unsafe extern "C" fn native_read_line(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let mut line = String::new();
    match std::io::stdin().read_line(&mut line) {
        Ok(0) => {
            *vp = NullValue();
        }
        Ok(_) => {
            set_string_rval(cx, vp, &line);
        }
        Err(_) => {
            *vp = NullValue();
        }
    }
    true
}

unsafe extern "C" fn native_exit(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let code = if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        if arg.is_int32() {
            arg.to_int32()
        } else {
            0
        }
    } else {
        0
    };
    std::process::exit(code);
}

unsafe extern "C" fn native_get_env(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let vars: HashMap<String, String> = std::env::vars().collect();
    let json = serde_json::to_string(&vars).unwrap_or_else(|_| "{}".to_string());
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_get_argv(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args: Vec<String> = std::env::args().collect();
    let json = serde_json::to_string(&args).unwrap_or_else(|_| "[]".to_string());
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_platform(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    set_string_rval(cx, vp, std::env::consts::OS);
    true
}

unsafe extern "C" fn native_arch(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    set_string_rval(cx, vp, std::env::consts::ARCH);
    true
}

unsafe extern "C" fn native_version(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    set_string_rval(cx, vp, env!("CARGO_PKG_VERSION"));
    true
}

static START_TIME: OnceLock<Instant> = OnceLock::new();

fn get_start_time() -> &'static Instant {
    START_TIME.get_or_init(Instant::now)
}

unsafe extern "C" fn native_now(
    _cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let elapsed = get_start_time().elapsed().as_secs_f64() * 1000.0;
    *vp = DoubleValue(elapsed);
    true
}

#[cfg(feature = "bench")]
unsafe extern "C" fn native_bench_noop(
    _cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    *vp = UndefinedValue();
    true
}

#[cfg(feature = "bench")]
unsafe extern "C" fn native_bench_add(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        let a = *args.argv_.add(0);
        let b = *args.argv_.add(1);
        let sum = a.to_int32() + b.to_int32();
        *vp = Int32Value(sum);
    } else {
        *vp = UndefinedValue();
    }
    true
}

unsafe extern "C" fn native_print(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let mut output = Vec::new();

    let cx_wrapped = NonNull::new(cx).map(|p| JSContext::from_ptr(p));

    for i in 0..args.argc_ as usize {
        let arg = *args.argv_.add(i);
        if arg.is_string() {
            let jsstr = arg.to_string();
            if let (Some(non_null_str), Some(ref cx_ref)) = (NonNull::new(jsstr), &cx_wrapped) {
                let s = jsstr_to_string(cx_ref, non_null_str);
                output.push(s);
            } else {
                output.push("[string]".to_string());
            }
        } else if arg.is_int32() {
            output.push(format!("{}", arg.to_int32()));
        } else if arg.is_double() {
            output.push(format!("{}", arg.to_double()));
        } else if arg.is_boolean() {
            output.push(format!("{}", arg.to_boolean()));
        } else if arg.is_null() {
            output.push("null".to_string());
        } else if arg.is_undefined() {
            output.push("undefined".to_string());
        } else {
            output.push("[object]".to_string());
        }
    }

    println!("{}", output.join(" "));
    *vp = mozjs::jsval::UndefinedValue();
    true
}

unsafe fn write_stdio(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
    to_stderr: bool,
) -> bool {
    use std::io::Write;
    let args = JS_CallArgsFromVp(argc, vp);
    let mut ok = true;
    if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        let bytes: Vec<u8> = if arg.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                if let Some(nn) = NonNull::new(arg.to_string()) {
                    jsstr_to_string(&cx_wrapped, nn).into_bytes()
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            }
        } else if arg.is_object() {
            let obj = arg.to_object();
            if jsapi::JS_IsArrayBufferViewObject(obj)
                && jsapi::JS::EnsureNonInlineArrayBufferOrView(cx, obj)
            {
                let mut len = 0usize;
                let mut is_shared = false;
                let mut ptr: *mut u8 = std::ptr::null_mut();
                jsapi::js::GetArrayBufferViewLengthAndData(obj, &mut len, &mut is_shared, &mut ptr);
                if !ptr.is_null() && len > 0 {
                    std::slice::from_raw_parts(ptr, len).to_vec()
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        let res = if to_stderr {
            let mut err = std::io::stderr().lock();
            err.write_all(&bytes).and_then(|_| err.flush())
        } else {
            let mut out = std::io::stdout().lock();
            out.write_all(&bytes).and_then(|_| out.flush())
        };
        ok = res.is_ok();
    }
    *vp = BooleanValue(ok);
    true
}

unsafe extern "C" fn native_stdout_write(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    write_stdio(cx, argc, vp, false)
}

unsafe extern "C" fn native_stderr_write(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    write_stdio(cx, argc, vp, true)
}

unsafe extern "C" fn native_isatty(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    use std::io::IsTerminal;
    let args = JS_CallArgsFromVp(argc, vp);
    let is_tty = if args.argc_ >= 1 {
        let fd_val = *args.argv_.add(0);
        if fd_val.is_int32() {
            match fd_val.to_int32() {
                0 => std::io::stdin().is_terminal(),
                1 => std::io::stdout().is_terminal(),
                2 => std::io::stderr().is_terminal(),
                #[cfg(unix)]
                fd if fd > 2 => {
                    extern "C" {
                        fn isatty(fd: std::os::raw::c_int) -> std::os::raw::c_int;
                    }
                    isatty(fd) != 0
                }
                _ => false,
            }
        } else {
            false
        }
    } else {
        false
    };
    *vp = BooleanValue(is_tty);
    true
}

unsafe extern "C" fn native_os_cpus(
    _cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let count = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    *vp = Int32Value(count as i32);
    true
}

unsafe extern "C" fn native_os_memory(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let mut total = 0u64;
    let mut free = 0u64;
    if let Ok(info) = std::fs::read_to_string("/proc/meminfo") {
        for line in info.lines() {
            if line.starts_with("MemTotal:") {
                if let Some(val) = line
                    .split_whitespace()
                    .nth(1)
                    .and_then(|v| v.parse::<u64>().ok())
                {
                    total = val * 1024;
                }
            } else if (line.starts_with("MemAvailable:") || line.starts_with("MemFree:"))
                && free == 0
            {
                if let Some(val) = line
                    .split_whitespace()
                    .nth(1)
                    .and_then(|v| v.parse::<u64>().ok())
                {
                    free = val * 1024;
                }
            }
        }
    }
    let json = format!(r#"{{"total":{},"free":{}}}"#, total, free);
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_os_homedir(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| "/".into());
    set_string_rval(cx, vp, &home);
    true
}

unsafe extern "C" fn native_os_hostname(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let hostname = std::fs::read_to_string("/etc/hostname")
        .map(|s| s.trim().to_string())
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "localhost".into());
    set_string_rval(cx, vp, &hostname);
    true
}

unsafe extern "C" fn native_http_listen(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32() as u16
    } else {
        3000
    };

    let host = if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            jsstr_to_string(
                &cx_wrapped,
                NonNull::new((*args.argv_.add(1)).to_string()).unwrap(),
            )
        } else {
            "0.0.0.0".to_string()
        }
    } else {
        "0.0.0.0".to_string()
    };

    match http::start_listener(port, &host) {
        Ok(id) => {
            *vp = Int32Value(id as i32);
        }
        Err(err) => {
            tracing::error!("Failed to start HTTP server: {}", err);
            *vp = Int32Value(-1);
        }
    }
    true
}

unsafe extern "C" fn native_http_poll_requests(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = http::poll_requests();
    set_string_rval(cx, vp, &json);
    true
}

fn parse_http_headers_json(headers_json: &str) -> Vec<(String, String)> {
    if let Ok(pairs) = serde_json::from_str::<Vec<(String, String)>>(headers_json) {
        return pairs;
    }
    if let Ok(map) =
        serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(headers_json)
    {
        let mut out = Vec::new();
        for (k, v) in map {
            match v {
                serde_json::Value::Array(items) => {
                    for item in items {
                        match item {
                            serde_json::Value::String(s) => out.push((k.clone(), s)),
                            serde_json::Value::Null => {}
                            other => out.push((k.clone(), other.to_string())),
                        }
                    }
                }
                serde_json::Value::String(s) => out.push((k, s)),
                serde_json::Value::Null => {}
                other => out.push((k, other.to_string())),
            }
        }
        return out;
    }
    Vec::new()
}

unsafe extern "C" fn native_http_respond(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 4 {
        let req_id_val = *args.argv_.add(0);
        let status_val = *args.argv_.add(1);
        let headers_val = *args.argv_.add(2);
        let body_val = *args.argv_.add(3);

        let req_id = js_arg_opt_u64(req_id_val).unwrap_or(0);

        let status = if status_val.is_int32() {
            status_val.to_int32() as u16
        } else {
            200
        };

        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let headers_json = if headers_val.is_string() {
                jsstr_to_string(&cx_wrapped, NonNull::new(headers_val.to_string()).unwrap())
            } else {
                "[]".to_string()
            };

            let body = if body_val.is_null_or_undefined() {
                Vec::new()
            } else {
                js_val_to_bytes(cx, body_val)
            };

            let headers = parse_http_headers_json(&headers_json);

            let ok = http::send_response(req_id, status, headers, body);
            *vp = BooleanValue(ok);
            return true;
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_h2_listen(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32() as u16
    } else {
        0
    };

    if let Some(cx_non_null) = NonNull::new(cx) {
        let cx_wrapped = JSContext::from_ptr(cx_non_null);
        let host = if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() {
            jsstr_to_string(
                &cx_wrapped,
                NonNull::new((*args.argv_.add(1)).to_string()).unwrap(),
            )
        } else {
            "127.0.0.1".to_string()
        };
        let cert_pem = if args.argc_ >= 3 && (*args.argv_.add(2)).is_string() {
            jsstr_to_string(
                &cx_wrapped,
                NonNull::new((*args.argv_.add(2)).to_string()).unwrap(),
            )
        } else {
            String::new()
        };
        let key_pem = if args.argc_ >= 4 && (*args.argv_.add(3)).is_string() {
            jsstr_to_string(
                &cx_wrapped,
                NonNull::new((*args.argv_.add(3)).to_string()).unwrap(),
            )
        } else {
            String::new()
        };

        let json = match http2::start_server(port, &host, &cert_pem, &key_pem) {
            Ok((id, actual_port)) => format!("{{\"id\":{},\"port\":{}}}", id, actual_port),
            Err(err) => serde_json::json!({ "error": err }).to_string(),
        };
        set_string_rval(cx, vp, &json);
        return true;
    }
    set_string_rval(cx, vp, "{\"error\":\"No JSContext\"}");
    true
}

unsafe extern "C" fn native_h2_poll_requests(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = http2::poll_server_requests();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_h2_respond(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 4 {
        let stream_val = *args.argv_.add(0);
        let status_val = *args.argv_.add(1);
        let headers_val = *args.argv_.add(2);
        let body_val = *args.argv_.add(3);

        let stream_id = if stream_val.is_int32() {
            stream_val.to_int32() as u64
        } else if stream_val.is_double() {
            stream_val.to_double() as u64
        } else {
            0
        };
        let status = if status_val.is_int32() {
            status_val.to_int32() as u16
        } else {
            200
        };

        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let headers_json = if headers_val.is_string() {
                jsstr_to_string(&cx_wrapped, NonNull::new(headers_val.to_string()).unwrap())
            } else {
                "{}".to_string()
            };
            let body_b64 = if body_val.is_string() {
                jsstr_to_string(&cx_wrapped, NonNull::new(body_val.to_string()).unwrap())
            } else {
                String::new()
            };
            let headers: HashMap<String, String> =
                serde_json::from_str(&headers_json).unwrap_or_default();
            let ok = http2::send_response(stream_id, status, headers, &body_b64);
            *vp = BooleanValue(ok);
            return true;
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_h2_close_server(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let id_val = *args.argv_.add(0);
        let server_id = if id_val.is_int32() {
            id_val.to_int32() as u64
        } else if id_val.is_double() {
            id_val.to_double() as u64
        } else {
            0
        };
        *vp = BooleanValue(http2::close_server(server_id));
        return true;
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_h2_connect(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let url = if (*args.argv_.add(0)).is_string() {
                jsstr_to_string(
                    &cx_wrapped,
                    NonNull::new((*args.argv_.add(0)).to_string()).unwrap(),
                )
            } else {
                String::new()
            };
            let reject_unauthorized = if args.argc_ >= 2 && (*args.argv_.add(1)).is_boolean() {
                (*args.argv_.add(1)).to_boolean()
            } else {
                true
            };
            let json = match http2::connect_client(&url, reject_unauthorized) {
                Ok(id) => format!("{{\"id\":{}}}", id),
                Err(err) => serde_json::json!({ "error": err }).to_string(),
            };
            set_string_rval(cx, vp, &json);
            return true;
        }
    }
    set_string_rval(cx, vp, "{\"error\":\"Missing URL\"}");
    true
}

unsafe extern "C" fn native_h2_request(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 5 {
        let sess_val = *args.argv_.add(0);
        let session_id = if sess_val.is_int32() {
            sess_val.to_int32() as u64
        } else if sess_val.is_double() {
            sess_val.to_double() as u64
        } else {
            0
        };
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let method = if (*args.argv_.add(1)).is_string() {
                jsstr_to_string(
                    &cx_wrapped,
                    NonNull::new((*args.argv_.add(1)).to_string()).unwrap(),
                )
            } else {
                "GET".to_string()
            };
            let path = if (*args.argv_.add(2)).is_string() {
                jsstr_to_string(
                    &cx_wrapped,
                    NonNull::new((*args.argv_.add(2)).to_string()).unwrap(),
                )
            } else {
                "/".to_string()
            };
            let headers_json = if (*args.argv_.add(3)).is_string() {
                jsstr_to_string(
                    &cx_wrapped,
                    NonNull::new((*args.argv_.add(3)).to_string()).unwrap(),
                )
            } else {
                "{}".to_string()
            };
            let body_b64 = if (*args.argv_.add(4)).is_string() {
                jsstr_to_string(
                    &cx_wrapped,
                    NonNull::new((*args.argv_.add(4)).to_string()).unwrap(),
                )
            } else {
                String::new()
            };
            let headers: HashMap<String, String> =
                serde_json::from_str(&headers_json).unwrap_or_default();
            let json = match http2::client_request(session_id, &method, &path, headers, &body_b64) {
                Ok(stream_id) => format!("{{\"stream_id\":{}}}", stream_id),
                Err(err) => serde_json::json!({ "error": err }).to_string(),
            };
            set_string_rval(cx, vp, &json);
            return true;
        }
    }
    set_string_rval(cx, vp, "{\"error\":\"Invalid arguments\"}");
    true
}

unsafe extern "C" fn native_h2_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let id_val = *args.argv_.add(0);
        let session_id = if id_val.is_int32() {
            id_val.to_int32() as u64
        } else if id_val.is_double() {
            id_val.to_double() as u64
        } else {
            0
        };
        *vp = BooleanValue(http2::close_client(session_id));
        return true;
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_h2_poll_client_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = http2::poll_client_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_http_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let id_val = *args.argv_.add(0);
        let server_id = if id_val.is_int32() {
            id_val.to_int32() as u64
        } else if id_val.is_double() {
            id_val.to_double() as u64
        } else {
            0
        };
        http::stop_server(server_id);
    }
    *vp = BooleanValue(true);
    true
}

unsafe extern "C" fn native_http_take_bytes(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        if let Some(chunk_id) = js_arg_opt_u64(*args.argv_.add(0)) {
            if let Some(bytes) = http::take_body_bytes(chunk_id) {
                if let Some(val) = bytes_to_uint8array(cx, &bytes) {
                    *vp = val;
                    return true;
                }
            }
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_http_destroy(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let ok = if args.argc_ >= 1 {
        js_arg_opt_u64(*args.argv_.add(0))
            .map(http::destroy_request_socket)
            .unwrap_or(false)
    } else {
        false
    };
    *vp = BooleanValue(ok);
    true
}

unsafe extern "C" fn native_http_address(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        if let Some(server_id) = js_arg_opt_u64(*args.argv_.add(0)) {
            if let Some(addr) = http::get_server_addr(server_id) {
                let family = if addr.is_ipv6() { "IPv6" } else { "IPv4" };
                let json = serde_json::json!({
                    "address": addr.ip().to_string(),
                    "family": family,
                    "port": addr.port(),
                })
                .to_string();
                set_string_rval(cx, vp, &json);
                return true;
            }
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_crypto_hash(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let algo_arg = *args.argv_.add(0);
            let data_arg = *args.argv_.add(1);

            let algo = if algo_arg.is_string() {
                jsstr_to_string(&cx_wrapped, NonNull::new(algo_arg.to_string()).unwrap())
            } else {
                "sha256".to_string()
            };

            let data = if data_arg.is_string() {
                jsstr_to_string(&cx_wrapped, NonNull::new(data_arg.to_string()).unwrap())
            } else {
                String::new()
            };

            let digest_hex = match algo.to_lowercase().as_str() {
                "sha256" => {
                    let mut hasher = Sha256::new();
                    hasher.update(data.as_bytes());
                    format!("{:x}", hasher.finalize())
                }
                "sha512" => {
                    let mut hasher = Sha512::new();
                    hasher.update(data.as_bytes());
                    format!("{:x}", hasher.finalize())
                }
                "sha384" => {
                    let mut hasher = Sha384::new();
                    hasher.update(data.as_bytes());
                    format!("{:x}", hasher.finalize())
                }
                "md5" => {
                    let mut hasher = Md5::new();
                    hasher.update(data.as_bytes());
                    format!("{:x}", hasher.finalize())
                }
                _ => {
                    let mut hasher = Sha256::new();
                    hasher.update(data.as_bytes());
                    format!("{:x}", hasher.finalize())
                }
            };

            set_string_rval(cx, vp, &digest_hex);
            return true;
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_crypto_random_bytes(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let size = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32().max(0) as usize
    } else {
        16
    };

    let mut bytes = vec![0u8; size];
    rand::thread_rng().fill_bytes(&mut bytes);
    let mut hex = String::with_capacity(size * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{:02x}", b);
    }
    set_string_rval(cx, vp, &hex);
    true
}

unsafe extern "C" fn native_crypto_random_uuid(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let id = Uuid::new_v4().to_string();
    set_string_rval(cx, vp, &id);
    true
}

unsafe fn arg_as_string(cx: &JSContext, val: JSVal) -> String {
    if val.is_string() {
        jsstr_to_string(cx, NonNull::new(val.to_string()).unwrap())
    } else {
        String::new()
    }
}

unsafe extern "C" fn native_crypto_hash_hex(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let algo = arg_as_string(&cx_wrapped, *args.argv_.add(0));
            let data_hex = arg_as_string(&cx_wrapped, *args.argv_.add(1));
            match crypto::hash_hex(&algo, &data_hex) {
                Ok(hex) => set_string_rval(cx, vp, &hex),
                Err(_) => set_string_rval(cx, vp, ""),
            }
            return true;
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_crypto_hmac(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 3 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let algo = arg_as_string(&cx_wrapped, *args.argv_.add(0));
            let key_hex = arg_as_string(&cx_wrapped, *args.argv_.add(1));
            let data_hex = arg_as_string(&cx_wrapped, *args.argv_.add(2));
            match crypto::hmac_hex(&algo, &key_hex, &data_hex) {
                Ok(hex) => set_string_rval(cx, vp, &hex),
                Err(_) => set_string_rval(cx, vp, ""),
            }
            return true;
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_crypto_pbkdf2(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 5 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let pass_hex = arg_as_string(&cx_wrapped, *args.argv_.add(0));
            let salt_hex = arg_as_string(&cx_wrapped, *args.argv_.add(1));
            let iters_val = *args.argv_.add(2);
            let iterations = if iters_val.is_int32() {
                iters_val.to_int32().max(1) as u32
            } else if iters_val.is_double() {
                iters_val.to_double().max(1.0) as u32
            } else {
                1
            };
            let keylen_val = *args.argv_.add(3);
            let keylen = if keylen_val.is_int32() {
                keylen_val.to_int32().max(0) as usize
            } else if keylen_val.is_double() {
                keylen_val.to_double().max(0.0) as usize
            } else {
                32
            };
            let digest = arg_as_string(&cx_wrapped, *args.argv_.add(4));
            match crypto::pbkdf2_hex(&pass_hex, &salt_hex, iterations, keylen, &digest) {
                Ok(hex) => set_string_rval(cx, vp, &hex),
                Err(_) => set_string_rval(cx, vp, ""),
            }
            return true;
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_crypto_timing_safe_equal(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let a_hex = arg_as_string(&cx_wrapped, *args.argv_.add(0));
            let b_hex = arg_as_string(&cx_wrapped, *args.argv_.add(1));
            match crypto::timing_safe_equal_hex(&a_hex, &b_hex) {
                Ok(eq) => {
                    *vp = BooleanValue(eq);
                    return true;
                }
                Err(_) => {
                    jsapi::JS_ReportErrorASCII(
                        cx,
                        c"ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH: Input buffers must have the same byte length".as_ptr(),
                    );
                    return false;
                }
            }
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_crypto_cipher(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 7 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let algo = arg_as_string(&cx_wrapped, *args.argv_.add(0));
            let key_hex = arg_as_string(&cx_wrapped, *args.argv_.add(1));
            let iv_hex = arg_as_string(&cx_wrapped, *args.argv_.add(2));
            let data_hex = arg_as_string(&cx_wrapped, *args.argv_.add(3));
            let aad_hex = arg_as_string(&cx_wrapped, *args.argv_.add(4));
            let tag_hex = arg_as_string(&cx_wrapped, *args.argv_.add(5));
            let is_encrypt = (*args.argv_.add(6)).is_boolean() && (*args.argv_.add(6)).to_boolean();
            let padded = if args.argc_ >= 8 && (*args.argv_.add(7)).is_boolean() {
                (*args.argv_.add(7)).to_boolean()
            } else {
                true
            };
            let json = crypto::cipher_op_with_padding(
                &algo, &key_hex, &iv_hex, &data_hex, &aad_hex, &tag_hex, is_encrypt, padded,
            );
            set_string_rval(cx, vp, &json);
            return true;
        }
    }
    set_string_rval(cx, vp, r#"{"ok":false,"error":"Invalid arguments"}"#);
    true
}

unsafe extern "C" fn native_ws_connect(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let url = arg_as_string(&cx_wrapped, *args.argv_.add(0));
            let id = ws::ws_connect(&url);
            *vp = DoubleValue(id as f64);
            return true;
        }
    }
    *vp = DoubleValue(0.0);
    true
}

unsafe extern "C" fn native_ws_send(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 3 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let id_val = *args.argv_.add(0);
            let id = if id_val.is_double() {
                id_val.to_double() as u64
            } else if id_val.is_int32() {
                id_val.to_int32().max(0) as u64
            } else {
                0
            };
            let is_binary = (*args.argv_.add(1)).is_boolean() && (*args.argv_.add(1)).to_boolean();
            let data = arg_as_string(&cx_wrapped, *args.argv_.add(2));
            let ok = ws::ws_send(id, is_binary, &data).is_ok();
            *vp = BooleanValue(ok);
            return true;
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_ws_close(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let id_val = *args.argv_.add(0);
            let id = if id_val.is_double() {
                id_val.to_double() as u64
            } else if id_val.is_int32() {
                id_val.to_int32().max(0) as u64
            } else {
                0
            };
            let code = if args.argc_ >= 2 && (*args.argv_.add(1)).is_int32() {
                let c = (*args.argv_.add(1)).to_int32();
                if c >= 1000 {
                    Some(c as u16)
                } else {
                    None
                }
            } else {
                None
            };
            let reason = if args.argc_ >= 3 {
                arg_as_string(&cx_wrapped, *args.argv_.add(2))
            } else {
                String::new()
            };
            ws::ws_close(id, code, &reason);
        }
    }
    *vp = UndefinedValue();
    true
}

unsafe extern "C" fn native_ws_server_start(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32().max(0) as u16
    } else {
        0
    };
    let host = if args.argc_ >= 2 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            arg_as_string(&cx_wrapped, *args.argv_.add(1))
        } else {
            "127.0.0.1".to_string()
        }
    } else {
        "127.0.0.1".to_string()
    };

    let json = match ws::ws_server_start(port, &host) {
        Ok((server_id, bound_port)) => {
            format!(
                r#"{{"ok":true,"server_id":{},"port":{}}}"#,
                server_id, bound_port
            )
        }
        Err(err) => serde_json::json!({ "ok": false, "error": err }).to_string(),
    };
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_ws_server_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let id_val = *args.argv_.add(0);
        let id = if id_val.is_double() {
            id_val.to_double() as u64
        } else if id_val.is_int32() {
            id_val.to_int32().max(0) as u64
        } else {
            0
        };
        ws::ws_server_close(id);
    }
    *vp = UndefinedValue();
    true
}

unsafe extern "C" fn native_ws_poll_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = ws::poll_ws_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_http_client_request(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 4 {
        let id_val = *args.argv_.add(0);
        let method_val = *args.argv_.add(1);
        let url_val = *args.argv_.add(2);
        let headers_val = *args.argv_.add(3);
        let body_val = if args.argc_ >= 5 {
            *args.argv_.add(4)
        } else {
            UndefinedValue()
        };

        let id = if id_val.is_int32() {
            id_val.to_int32() as u64
        } else if id_val.is_double() {
            id_val.to_double() as u64
        } else {
            0
        };

        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let method = if method_val.is_string() {
                jsstr_to_string(&cx_wrapped, NonNull::new(method_val.to_string()).unwrap())
            } else {
                "GET".to_string()
            };

            let url_str = if url_val.is_string() {
                jsstr_to_string(&cx_wrapped, NonNull::new(url_val.to_string()).unwrap())
            } else {
                String::new()
            };

            let headers_json = if headers_val.is_string() {
                jsstr_to_string(&cx_wrapped, NonNull::new(headers_val.to_string()).unwrap())
            } else {
                "{}".to_string()
            };

            let body = if body_val.is_null_or_undefined() {
                None
            } else {
                Some(js_val_to_bytes(cx, body_val))
            };

            let headers = parse_http_headers_json(&headers_json);

            let reject_unauthorized = if args.argc_ >= 6 {
                let ru_val = *args.argv_.add(5);
                if ru_val.is_boolean() {
                    ru_val.to_boolean()
                } else {
                    true
                }
            } else {
                true
            };

            http::send_client_request(id, method, url_str, headers, body, reject_unauthorized);
            *vp = BooleanValue(true);
            return true;
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_https_listen(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32() as u16
    } else {
        443
    };

    let Some(cx_non_null) = NonNull::new(cx) else {
        *vp = Int32Value(-1);
        return true;
    };
    let cx_wrapped = JSContext::from_ptr(cx_non_null);

    let host = if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() {
        jsstr_to_string(
            &cx_wrapped,
            NonNull::new((*args.argv_.add(1)).to_string()).unwrap(),
        )
    } else {
        "0.0.0.0".to_string()
    };

    let cert_pem = if args.argc_ >= 3 && (*args.argv_.add(2)).is_string() {
        jsstr_to_string(
            &cx_wrapped,
            NonNull::new((*args.argv_.add(2)).to_string()).unwrap(),
        )
    } else {
        String::new()
    };

    let key_pem = if args.argc_ >= 4 && (*args.argv_.add(3)).is_string() {
        jsstr_to_string(
            &cx_wrapped,
            NonNull::new((*args.argv_.add(3)).to_string()).unwrap(),
        )
    } else {
        String::new()
    };

    match http::start_https_listener(port, &host, &cert_pem, &key_pem) {
        Ok(id) => *vp = Int32Value(id as i32),
        Err(err) => {
            tracing::error!("Failed to start HTTPS server: {}", err);
            *vp = Int32Value(-1);
        }
    }
    true
}

unsafe extern "C" fn native_http_poll_client_responses(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = http::poll_client_responses();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_tuner_get_metrics(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let metrics = http::SUPERVISOR.metrics();
    let json = serde_json::to_string(&metrics).unwrap_or_else(|_| "{}".to_string());
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_zlib_gzip(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        if arg.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let hex_in = jsstr_to_string(&cx_wrapped, NonNull::new(arg.to_string()).unwrap());
                if let Some(bytes) = zlib::hex_to_bytes(&hex_in) {
                    if let Ok(compressed) = zlib::gzip_compress(&bytes) {
                        let hex_out = zlib::bytes_to_hex(&compressed);
                        set_string_rval(cx, vp, &hex_out);
                        return true;
                    }
                }
            }
        }
    }
    set_string_rval(cx, vp, "");
    true
}

unsafe fn native_zlib_decompress_impl(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
    is_gzip: bool,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let max_output_len = if args.argc_ >= 2 {
        let limit_val = *args.argv_.add(1);
        if limit_val.is_int32() && limit_val.to_int32() > 0 {
            limit_val.to_int32() as usize
        } else if limit_val.is_double()
            && limit_val.to_double().is_finite()
            && limit_val.to_double() > 0.0
        {
            limit_val.to_double() as usize
        } else {
            zlib::DEFAULT_MAX_OUTPUT_LENGTH
        }
    } else {
        zlib::DEFAULT_MAX_OUTPUT_LENGTH
    };

    if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        if arg.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let hex_in = jsstr_to_string(&cx_wrapped, NonNull::new(arg.to_string()).unwrap());
                if let Some(bytes) = zlib::hex_to_bytes(&hex_in) {
                    let res = if is_gzip {
                        zlib::gzip_decompress_with_limit(&bytes, max_output_len)
                    } else {
                        zlib::deflate_decompress_with_limit(&bytes, max_output_len)
                    };
                    match res {
                        Ok(decompressed) => {
                            let hex_out = zlib::bytes_to_hex(&decompressed);
                            set_string_rval(cx, vp, &hex_out);
                            return true;
                        }
                        Err(err) => {
                            let c_err = CString::new(err).unwrap_or_else(|_| {
                                CString::new("Zlib decompress failed").unwrap()
                            });
                            jsapi::JS_ReportErrorASCII(cx, c"%s".as_ptr(), c_err.as_ptr());
                            return false;
                        }
                    }
                }
            }
        }
    }
    set_string_rval(cx, vp, "");
    true
}

unsafe extern "C" fn native_zlib_gunzip(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    native_zlib_decompress_impl(cx, argc, vp, true)
}

unsafe extern "C" fn native_zlib_deflate(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        if arg.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let hex_in = jsstr_to_string(&cx_wrapped, NonNull::new(arg.to_string()).unwrap());
                if let Some(bytes) = zlib::hex_to_bytes(&hex_in) {
                    if let Ok(compressed) = zlib::deflate_compress(&bytes) {
                        let hex_out = zlib::bytes_to_hex(&compressed);
                        set_string_rval(cx, vp, &hex_out);
                        return true;
                    }
                }
            }
        }
    }
    set_string_rval(cx, vp, "");
    true
}

unsafe extern "C" fn native_zlib_inflate(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    native_zlib_decompress_impl(cx, argc, vp, false)
}

unsafe extern "C" fn native_net_server_listen(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32() as u16
    } else {
        0
    };

    let host = if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            jsstr_to_string(
                &cx_wrapped,
                NonNull::new((*args.argv_.add(1)).to_string()).unwrap(),
            )
        } else {
            "0.0.0.0".to_string()
        }
    } else {
        "0.0.0.0".to_string()
    };

    match net::start_net_server(port, &host) {
        Ok(id) => *vp = Int32Value(id as i32),
        Err(_) => *vp = Int32Value(-1),
    }
    true
}

unsafe extern "C" fn native_net_server_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let id_val = *args.argv_.add(0);
        let id = if id_val.is_int32() {
            id_val.to_int32() as u64
        } else if id_val.is_double() {
            id_val.to_double() as u64
        } else {
            0
        };
        net::close_net_server(id);
    }
    *vp = BooleanValue(true);
    true
}

unsafe extern "C" fn native_net_connect(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32() as u16
    } else {
        0
    };

    let host = if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            jsstr_to_string(
                &cx_wrapped,
                NonNull::new((*args.argv_.add(1)).to_string()).unwrap(),
            )
        } else {
            "127.0.0.1".to_string()
        }
    } else {
        "127.0.0.1".to_string()
    };

    let socket_id = net::connect_net_socket(port, &host);
    *vp = Int32Value(socket_id as i32);
    true
}

unsafe extern "C" fn native_net_write(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        let id_val = *args.argv_.add(0);
        let hex_val = *args.argv_.add(1);

        let socket_id = if id_val.is_int32() {
            id_val.to_int32() as u64
        } else if id_val.is_double() {
            id_val.to_double() as u64
        } else {
            0
        };

        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            if hex_val.is_string() {
                let hex_str =
                    jsstr_to_string(&cx_wrapped, NonNull::new(hex_val.to_string()).unwrap());
                if let Some(bytes) = zlib::hex_to_bytes(&hex_str) {
                    let ok = net::write_net_socket(socket_id, bytes);
                    *vp = BooleanValue(ok);
                    return true;
                }
            }
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_net_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let id_val = *args.argv_.add(0);
        let id = if id_val.is_int32() {
            id_val.to_int32() as u64
        } else if id_val.is_double() {
            id_val.to_double() as u64
        } else {
            0
        };
        net::close_net_socket(id);
    }
    *vp = BooleanValue(true);
    true
}

unsafe extern "C" fn native_net_poll_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = net::poll_net_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_dlopen(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ < 2 {
        let msg = CString::new("dlopen requires (filename, exports)").unwrap();
        jsapi::JS_ReportErrorASCII(cx, c"%s".as_ptr(), msg.as_ptr());
        return false;
    }
    let filename_val = *args.argv_.add(0);
    let exports_val = *args.argv_.add(1);
    if !filename_val.is_string() || !exports_val.is_object() {
        let msg = CString::new("dlopen requires (string, object)").unwrap();
        jsapi::JS_ReportErrorASCII(cx, c"%s".as_ptr(), msg.as_ptr());
        return false;
    }
    let Some(cx_non_null) = NonNull::new(cx) else {
        return false;
    };
    let cx_wrapped = JSContext::from_ptr(cx_non_null);
    let filename = jsstr_to_string(&cx_wrapped, NonNull::new(filename_val.to_string()).unwrap());
    let exports_obj = exports_val.to_object();

    match napi::dlopen_node_addon(cx, &filename, exports_obj) {
        Ok(res_val) => {
            *vp = res_val;
            true
        }
        Err(err) => {
            if !jsapi::JS_IsExceptionPending(cx) {
                let c_err =
                    CString::new(err).unwrap_or_else(|_| CString::new("dlopen failed").unwrap());
                jsapi::JS_ReportErrorASCII(cx, c"%s".as_ptr(), c_err.as_ptr());
            }
            false
        }
    }
}

unsafe extern "C" fn native_napi_poll_async_work(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let count = napi::poll_async_work(cx);
    if jsapi::JS_IsExceptionPending(cx) {
        return false;
    }
    *vp = Int32Value(count as i32);
    true
}

unsafe extern "C" fn native_napi_has_async_work(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    *vp = BooleanValue(napi::has_async_work_for_cx(cx));
    true
}

unsafe extern "C" fn native_dgram_create(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let mut type_str = "udp4".to_string();
    if args.argc_ >= 1 {
        let arg0 = *args.argv_.add(0);
        if arg0.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                type_str = jsstr_to_string(&cx_wrapped, NonNull::new(arg0.to_string()).unwrap());
            }
        }
    }
    let id = dgram::dgram_create(&type_str);
    *vp = DoubleValue(id as f64);
    true
}

unsafe extern "C" fn native_dgram_bind(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 3 {
        let id = (*args.argv_.add(0)).to_number() as u64;
        let port = (*args.argv_.add(1)).to_number() as u16;
        let host_val = *args.argv_.add(2);
        if host_val.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let host =
                    jsstr_to_string(&cx_wrapped, NonNull::new(host_val.to_string()).unwrap());
                let res = dgram::dgram_bind(id, port, &host);
                set_string_rval(cx, vp, &res);
                return true;
            }
        }
    }
    set_string_rval(cx, vp, r#"{"ok":false,"error":"Invalid arguments"}"#);
    true
}

unsafe extern "C" fn native_dgram_send(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 4 {
        let id = (*args.argv_.add(0)).to_number() as u64;
        let hex_val = *args.argv_.add(1);
        let port = (*args.argv_.add(2)).to_number() as u16;
        let host_val = *args.argv_.add(3);
        if hex_val.is_string() && host_val.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let data_hex =
                    jsstr_to_string(&cx_wrapped, NonNull::new(hex_val.to_string()).unwrap());
                let host =
                    jsstr_to_string(&cx_wrapped, NonNull::new(host_val.to_string()).unwrap());
                let res = dgram::dgram_send(id, &data_hex, port, &host);
                set_string_rval(cx, vp, &res);
                return true;
            }
        }
    }
    set_string_rval(cx, vp, r#"{"ok":false,"error":"Invalid arguments"}"#);
    true
}

unsafe extern "C" fn native_dgram_address(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let id = (*args.argv_.add(0)).to_number() as u64;
        let res = dgram::dgram_address(id);
        set_string_rval(cx, vp, &res);
        return true;
    }
    set_string_rval(cx, vp, r#"{"ok":false,"error":"Invalid arguments"}"#);
    true
}

unsafe extern "C" fn native_dgram_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let ok = if args.argc_ >= 1 {
        let id = (*args.argv_.add(0)).to_number() as u64;
        dgram::dgram_close(id)
    } else {
        false
    };
    *vp = BooleanValue(ok);
    true
}

unsafe extern "C" fn native_dgram_poll_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = dgram::dgram_poll_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_tls_connect(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let Some(cx_non_null) = NonNull::new(cx) else {
        *vp = Int32Value(-1);
        return true;
    };
    let cx_wrapped = JSContext::from_ptr(cx_non_null);

    let host = if args.argc_ >= 1 && (*args.argv_.add(0)).is_string() {
        jsstr_to_string(
            &cx_wrapped,
            NonNull::new((*args.argv_.add(0)).to_string()).unwrap(),
        )
    } else {
        "127.0.0.1".to_string()
    };

    let port = if args.argc_ >= 2 && (*args.argv_.add(1)).is_int32() {
        (*args.argv_.add(1)).to_int32() as u16
    } else if args.argc_ >= 2 && (*args.argv_.add(1)).is_double() {
        (*args.argv_.add(1)).to_double() as u16
    } else {
        443
    };

    let options_json = if args.argc_ >= 3 && (*args.argv_.add(2)).is_string() {
        jsstr_to_string(
            &cx_wrapped,
            NonNull::new((*args.argv_.add(2)).to_string()).unwrap(),
        )
    } else {
        "{}".to_string()
    };

    let socket_id = tls::connect_tls_socket(&host, port, &options_json);
    *vp = Int32Value(socket_id as i32);
    true
}

unsafe extern "C" fn native_tls_write(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        let id_val = *args.argv_.add(0);
        let hex_val = *args.argv_.add(1);
        let socket_id = if id_val.is_int32() {
            id_val.to_int32() as u64
        } else if id_val.is_double() {
            id_val.to_double() as u64
        } else {
            0
        };

        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            if hex_val.is_string() {
                let hex_str =
                    jsstr_to_string(&cx_wrapped, NonNull::new(hex_val.to_string()).unwrap());
                if let Some(bytes) = zlib::hex_to_bytes(&hex_str) {
                    let ok = tls::write_tls_socket(socket_id, bytes);
                    *vp = BooleanValue(ok);
                    return true;
                }
            }
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_tls_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let id_val = *args.argv_.add(0);
        let id = if id_val.is_int32() {
            id_val.to_int32() as u64
        } else if id_val.is_double() {
            id_val.to_double() as u64
        } else {
            0
        };
        tls::close_tls_socket(id);
    }
    *vp = BooleanValue(true);
    true
}

unsafe extern "C" fn native_tls_server_listen(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32() as u16
    } else {
        443
    };

    let Some(cx_non_null) = NonNull::new(cx) else {
        *vp = Int32Value(-1);
        return true;
    };
    let cx_wrapped = JSContext::from_ptr(cx_non_null);

    let host = if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() {
        jsstr_to_string(
            &cx_wrapped,
            NonNull::new((*args.argv_.add(1)).to_string()).unwrap(),
        )
    } else {
        "0.0.0.0".to_string()
    };

    let cert_pem = if args.argc_ >= 3 && (*args.argv_.add(2)).is_string() {
        jsstr_to_string(
            &cx_wrapped,
            NonNull::new((*args.argv_.add(2)).to_string()).unwrap(),
        )
    } else {
        String::new()
    };

    let key_pem = if args.argc_ >= 4 && (*args.argv_.add(3)).is_string() {
        jsstr_to_string(
            &cx_wrapped,
            NonNull::new((*args.argv_.add(3)).to_string()).unwrap(),
        )
    } else {
        String::new()
    };

    match tls::start_tls_server(port, &host, &cert_pem, &key_pem) {
        Ok(id) => *vp = Int32Value(id as i32),
        Err(err) => {
            tracing::error!("Failed to start TLS server: {}", err);
            *vp = Int32Value(-1);
        }
    }
    true
}

unsafe extern "C" fn native_tls_server_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let id_val = *args.argv_.add(0);
        let id = if id_val.is_int32() {
            id_val.to_int32() as u64
        } else if id_val.is_double() {
            id_val.to_double() as u64
        } else {
            0
        };
        tls::close_tls_server(id);
    }
    *vp = BooleanValue(true);
    true
}

unsafe extern "C" fn native_tls_poll_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = tls::poll_tls_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_dns_lookup(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let host = if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        if arg.is_string() {
            let jsstr = arg.to_string();
            if let Some(non_null) = NonNull::new(jsstr) {
                if let Some(cx_non_null) = NonNull::new(cx) {
                    let cx_wrapped = JSContext::from_ptr(cx_non_null);
                    jsstr_to_string(&cx_wrapped, non_null)
                } else {
                    String::new()
                }
            } else {
                String::new()
            }
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    let family = if args.argc_ >= 2 {
        let arg1 = *args.argv_.add(1);
        if arg1.is_int32() {
            arg1.to_int32() as u8
        } else {
            0
        }
    } else {
        0
    };

    match crate::dns::lookup_sync(&host, family) {
        Ok(entries) => {
            let json = serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_string());
            set_string_rval(cx, vp, &json);
        }
        Err(_) => {
            *vp = NullValue();
        }
    }
    true
}

unsafe extern "C" fn native_dns_lookup_async(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        let id = get_u64_arg(&args, 0);
        let host = get_string_arg(cx, &args, 1);
        let family = if args.argc_ >= 3 && (*args.argv_.add(2)).is_int32() {
            (*args.argv_.add(2)).to_int32().max(0) as u8
        } else {
            0
        };
        crate::dns::start_lookup_async(id, host, family);
        *vp = BooleanValue(true);
        return true;
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_dns_poll_results(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = crate::dns::poll_lookup_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_dns_has_pending(
    _cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    *vp = BooleanValue(crate::dns::has_pending_lookups());
    true
}

unsafe fn get_string_arg(cx: *mut jsapi::JSContext, args: &jsapi::CallArgs, idx: u32) -> String {
    if args.argc_ > idx {
        let arg = *args.argv_.add(idx as usize);
        if arg.is_string() {
            if let Some(non_null) = NonNull::new(arg.to_string()) {
                if let Some(cx_non_null) = NonNull::new(cx) {
                    let cx_wrapped = JSContext::from_ptr(cx_non_null);
                    return jsstr_to_string(&cx_wrapped, non_null);
                }
            }
        }
    }
    String::new()
}

unsafe fn get_u64_arg(args: &jsapi::CallArgs, idx: u32) -> u64 {
    if args.argc_ > idx {
        let arg = *args.argv_.add(idx as usize);
        if arg.is_int32() {
            return arg.to_int32().max(0) as u64;
        } else if arg.is_double() {
            return arg.to_double().max(0.0) as u64;
        }
    }
    0
}

unsafe extern "C" fn native_spawn_sync(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let cmd = get_string_arg(cx, &args, 0);
    let args_json = get_string_arg(cx, &args, 1);
    let options_json = get_string_arg(cx, &args, 2);
    let res = child_process::spawn_sync(&cmd, &args_json, &options_json);
    set_string_rval(cx, vp, &res);
    true
}

unsafe extern "C" fn native_spawn_async(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let cmd = get_string_arg(cx, &args, 0);
    let args_json = get_string_arg(cx, &args, 1);
    let options_json = get_string_arg(cx, &args, 2);
    let res = child_process::spawn_async(&cmd, &args_json, &options_json);
    set_string_rval(cx, vp, &res);
    true
}

unsafe extern "C" fn native_child_write_stdin(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    let data_hex = get_string_arg(cx, &args, 1);
    let ok = child_process::child_write_stdin(id, &data_hex);
    *vp = BooleanValue(ok);
    true
}

unsafe extern "C" fn native_child_end_stdin(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    let ok = child_process::child_end_stdin(id);
    *vp = BooleanValue(ok);
    true
}

unsafe extern "C" fn native_child_kill(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    let signal = get_string_arg(cx, &args, 1);
    let ok = child_process::child_kill(id, &signal);
    *vp = BooleanValue(ok);
    true
}

unsafe extern "C" fn native_child_poll_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = child_process::poll_child_events();
    set_string_rval(cx, vp, &json);
    true
}

thread_local! {
    static LAST_TEST_COUNTS: std::cell::RefCell<Option<(usize, usize, usize)>> = const { std::cell::RefCell::new(None) };
}

pub fn take_last_test_counts() -> Option<(usize, usize, usize)> {
    LAST_TEST_COUNTS.with(|c| c.borrow_mut().take())
}

unsafe extern "C" fn native_report_test_result(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let passed = get_u64_arg(&args, 0) as usize;
    let failed = get_u64_arg(&args, 1) as usize;
    let skipped = get_u64_arg(&args, 2) as usize;
    LAST_TEST_COUNTS.with(|c| {
        *c.borrow_mut() = Some((passed, failed, skipped));
    });
    *vp = UndefinedValue();
    true
}

unsafe extern "C" fn native_transpile_ts(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let source = get_string_arg(cx, &args, 0);
    let filename = if args.argc_ >= 2 {
        get_string_arg(cx, &args, 1)
    } else {
        "module.ts".to_string()
    };
    match ts::transpile_ts_with_map(&source, &filename) {
        Ok((js, map_opt)) => {
            if let Some(map_json) = map_opt {
                ts::register_source_map(&filename, &map_json);
            }
            set_string_rval(cx, vp, &js);
            true
        }
        Err(err) => {
            if let Ok(cmsg) = CString::new(err) {
                let fmt = CString::new("%s").unwrap();
                jsapi::JS_ReportErrorUTF8(cx, fmt.as_ptr(), cmsg.as_ptr());
            }
            false
        }
    }
}

unsafe extern "C" fn native_register_source_map(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let filename = get_string_arg(cx, &args, 0);
    let map_json = get_string_arg(cx, &args, 1);
    ts::register_source_map(&filename, &map_json);
    *vp = UndefinedValue();
    true
}

unsafe extern "C" fn native_resolve_ts_location(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let filename = get_string_arg(cx, &args, 0);
    let gen_line = if args.argc_ >= 2 {
        get_u64_arg(&args, 1) as u32
    } else {
        0
    };
    let gen_col = if args.argc_ >= 3 {
        get_u64_arg(&args, 2) as u32
    } else {
        1
    };
    if let Some((orig_line, orig_col)) = ts::resolve_ts_location(&filename, gen_line, gen_col) {
        let res = format!("{}:{}", orig_line, orig_col);
        set_string_rval(cx, vp, &res);
    } else {
        *vp = NullValue();
    }
    true
}

unsafe extern "C" fn native_worker_get_context(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = worker::get_worker_context_json();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_worker_spawn(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let script = get_string_arg(cx, &args, 0);
    let opts = get_string_arg(cx, &args, 1);
    match worker::spawn_worker(&script, &opts) {
        Ok(id) => {
            *vp = DoubleValue(id as f64);
            true
        }
        Err(_) => {
            *vp = Int32Value(-1);
            true
        }
    }
}

unsafe extern "C" fn native_worker_post_to_worker(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    let msg = get_string_arg(cx, &args, 1);
    let ok = worker::post_to_worker(id, &msg);
    *vp = BooleanValue(ok);
    true
}

unsafe extern "C" fn native_worker_post_to_parent(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let msg = get_string_arg(cx, &args, 0);
    let ok = worker::post_to_parent(&msg);
    *vp = BooleanValue(ok);
    true
}

unsafe extern "C" fn native_worker_poll_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = worker::poll_worker_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_worker_poll_inbox(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = worker::poll_worker_inbox();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_worker_terminate(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    let ok = worker::terminate_worker(id);
    *vp = BooleanValue(ok);
    true
}

unsafe extern "C" fn native_worker_is_terminated(
    _cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    *vp = BooleanValue(worker::is_worker_terminated());
    true
}

unsafe extern "C" fn native_sqlite_open(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let filename = get_string_arg(cx, &args, 0);
    let json = match sqlite::db_open(&filename) {
        Ok(id) => serde_json::json!({ "id": id }).to_string(),
        Err(e) => serde_json::json!({ "__error": e }).to_string(),
    };
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_sqlite_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    let ok = sqlite::db_close(id);
    *vp = BooleanValue(ok);
    true
}

unsafe extern "C" fn native_sqlite_exec(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    let sql = get_string_arg(cx, &args, 1);
    let json = match sqlite::db_exec(id, &sql) {
        Ok(()) => "{}".to_string(),
        Err(e) => serde_json::json!({ "__error": e }).to_string(),
    };
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_sqlite_run(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    let sql = get_string_arg(cx, &args, 1);
    let params = get_string_arg(cx, &args, 2);
    let json = match sqlite::db_run(id, &sql, &params) {
        Ok(s) => s,
        Err(e) => serde_json::json!({ "__error": e }).to_string(),
    };
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_sqlite_get(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    let sql = get_string_arg(cx, &args, 1);
    let params = get_string_arg(cx, &args, 2);
    let json = match sqlite::db_get(id, &sql, &params) {
        Ok(s) => s,
        Err(e) => serde_json::json!({ "__error": e }).to_string(),
    };
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_sqlite_all(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    let sql = get_string_arg(cx, &args, 1);
    let params = get_string_arg(cx, &args, 2);
    let json = match sqlite::db_all(id, &sql, &params) {
        Ok(s) => s,
        Err(e) => serde_json::json!({ "__error": e }).to_string(),
    };
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn worker_interrupt_callback(_cx: *mut jsapi::JSContext) -> bool {
    !worker::is_worker_terminated()
}

struct WorkerCxGuard;

impl WorkerCxGuard {
    fn enter(raw_cx: *mut jsapi::JSContext) -> Self {
        worker::register_worker_cx(raw_cx);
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
        let engine = get_shared_engine()?;

        let moz_runtime = MozRuntime::new(engine.0.handle());
        let traps = JobQueueTraps {
            getHostDefinedData: Some(jq_get_host_defined_data),
            getHostDefinedGlobal: Some(jq_get_host_defined_global),
            runJobs: Some(jq_run_jobs),
            traceNonGCThingMicroTask: Some(jq_trace_non_gc_thing_microtask),
        };
        let job_queue = unsafe { CreateJobQueue(&traps) };
        unsafe { SetJobQueue(moz_runtime.cx_no_gc(), job_queue as *mut jsapi::JobQueue) };
        http::set_tuner_enabled(config.enable_tuner);

        Ok(Self {
            moz_runtime: ManuallyDrop::new(moz_runtime),
            job_queue,
            _engine: engine,
            config,
        })
    }

    pub fn execute_script(&mut self, source: &str, filename: &str) -> Result<JsResult, CoreError> {
        let cx = self.moz_runtime.cx();
        let raw_cx = unsafe { cx.raw_cx() };
        let _worker_cx_guard = WorkerCxGuard::enter(raw_cx);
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
                let realm_cx = &mut realm;

                let native_funcs: &[(
                    &str,
                    unsafe extern "C" fn(
                        *mut jsapi::JSContext,
                        std::os::raw::c_uint,
                        *mut JSVal,
                    ) -> bool,
                    u32,
                )] = &[
                    ("print", native_print, 1),
                    ("__kod_stdout_write", native_stdout_write, 1),
                    ("__kod_stderr_write", native_stderr_write, 1),
                    ("__kod_isatty", native_isatty, 1),
                    ("__kod_now", native_now, 0),
                    #[cfg(feature = "bench")]
                    ("__kod_bench_noop", native_bench_noop, 0),
                    #[cfg(feature = "bench")]
                    ("__kod_bench_add", native_bench_add, 2),
                    ("__kod_read_file_sync", native_read_file_sync, 1),
                    ("__kod_write_file_sync", native_write_file_sync, 2),
                    ("__kod_file_exists", native_file_exists, 1),
                    ("__kod_resolve_module", native_resolve_module, 3),
                    ("__kod_stat_sync", native_stat_sync, 1),
                    ("__kod_mkdir_sync", native_mkdir_sync, 2),
                    ("__kod_rm_sync", native_rm_sync, 3),
                    ("__kod_fs_sync", native_fs_sync, 4),
                    ("__kod_fs_read_fd_sync", native_fs_read_fd_sync, 3),
                    ("__kod_fs_async", native_fs_async, 4),
                    ("__kod_fs_poll_events", native_fs_poll_events, 0),
                    ("__kod_fs_take_bytes", native_fs_take_bytes, 1),
                    ("__kod_fs_has_pending", native_fs_has_pending, 0),
                    ("__kod_cwd", native_cwd, 0),
                    ("__kod_pid", native_pid, 0),
                    ("__kod_read_line", native_read_line, 0),
                    ("__kod_exit", native_exit, 1),
                    ("__kod_get_env", native_get_env, 0),
                    ("__kod_get_argv", native_get_argv, 0),
                    ("__kod_platform", native_platform, 0),
                    ("__kod_arch", native_arch, 0),
                    ("__kod_version", native_version, 0),
                    ("__kod_os_cpus", native_os_cpus, 0),
                    ("__kod_os_memory", native_os_memory, 0),
                    ("__kod_os_homedir", native_os_homedir, 0),
                    ("__kod_os_hostname", native_os_hostname, 0),
                    ("__kod_http_listen", native_http_listen, 2),
                    ("__kod_http_poll_requests", native_http_poll_requests, 0),
                    ("__kod_http_respond", native_http_respond, 4),
                    ("__kod_http_close", native_http_close, 1),
                    ("__kod_http_take_bytes", native_http_take_bytes, 1),
                    ("__kod_http_destroy", native_http_destroy, 1),
                    ("__kod_http_address", native_http_address, 1),
                    ("__kod_http_client_request", native_http_client_request, 6),
                    (
                        "__kod_http_poll_client_responses",
                        native_http_poll_client_responses,
                        0,
                    ),
                    ("__kod_https_listen", native_https_listen, 4),
                    ("__kod_h2_listen", native_h2_listen, 4),
                    ("__kod_h2_poll_requests", native_h2_poll_requests, 0),
                    ("__kod_h2_respond", native_h2_respond, 4),
                    ("__kod_h2_close_server", native_h2_close_server, 1),
                    ("__kod_h2_connect", native_h2_connect, 2),
                    ("__kod_h2_request", native_h2_request, 5),
                    ("__kod_h2_close", native_h2_close, 1),
                    (
                        "__kod_h2_poll_client_events",
                        native_h2_poll_client_events,
                        0,
                    ),
                    ("__kod_crypto_hash", native_crypto_hash, 2),
                    ("__kod_crypto_hash_hex", native_crypto_hash_hex, 2),
                    ("__kod_crypto_hmac", native_crypto_hmac, 3),
                    ("__kod_crypto_pbkdf2", native_crypto_pbkdf2, 5),
                    (
                        "__kod_crypto_timing_safe_equal",
                        native_crypto_timing_safe_equal,
                        2,
                    ),
                    ("__kod_crypto_cipher", native_crypto_cipher, 7),
                    ("__kod_crypto_random_bytes", native_crypto_random_bytes, 1),
                    ("__kod_crypto_random_uuid", native_crypto_random_uuid, 0),
                    ("__kod_ws_connect", native_ws_connect, 1),
                    ("__kod_ws_send", native_ws_send, 3),
                    ("__kod_ws_close", native_ws_close, 3),
                    ("__kod_ws_server_start", native_ws_server_start, 2),
                    ("__kod_ws_server_close", native_ws_server_close, 1),
                    ("__kod_ws_poll_events", native_ws_poll_events, 0),
                    ("__kod_tuner_get_metrics", native_tuner_get_metrics, 0),
                    ("__kod_zlib_gzip", native_zlib_gzip, 1),
                    ("__kod_zlib_gunzip", native_zlib_gunzip, 2),
                    ("__kod_zlib_deflate", native_zlib_deflate, 1),
                    ("__kod_zlib_inflate", native_zlib_inflate, 2),
                    ("__kod_net_server_listen", native_net_server_listen, 2),
                    ("__kod_net_server_close", native_net_server_close, 1),
                    ("__kod_net_connect", native_net_connect, 2),
                    ("__kod_net_write", native_net_write, 2),
                    ("__kod_net_close", native_net_close, 1),
                    ("__kod_net_poll_events", native_net_poll_events, 0),
                    ("__kod_dlopen", native_dlopen, 2),
                    ("__kod_napi_poll_async_work", native_napi_poll_async_work, 0),
                    ("__kod_napi_has_async_work", native_napi_has_async_work, 0),
                    ("__kod_dgram_create", native_dgram_create, 1),
                    ("__kod_dgram_bind", native_dgram_bind, 3),
                    ("__kod_dgram_send", native_dgram_send, 4),
                    ("__kod_dgram_address", native_dgram_address, 1),
                    ("__kod_dgram_close", native_dgram_close, 1),
                    ("__kod_dgram_poll_events", native_dgram_poll_events, 0),
                    ("__kod_tls_connect", native_tls_connect, 3),
                    ("__kod_tls_write", native_tls_write, 2),
                    ("__kod_tls_close", native_tls_close, 1),
                    ("__kod_tls_server_listen", native_tls_server_listen, 4),
                    ("__kod_tls_server_close", native_tls_server_close, 1),
                    ("__kod_tls_poll_events", native_tls_poll_events, 0),
                    ("__kod_dns_lookup", native_dns_lookup, 2),
                    ("__kod_dns_lookup_async", native_dns_lookup_async, 3),
                    ("__kod_dns_poll_results", native_dns_poll_results, 0),
                    ("__kod_dns_has_pending", native_dns_has_pending, 0),
                    ("__kod_spawn_sync", native_spawn_sync, 3),
                    ("__kod_spawn_async", native_spawn_async, 3),
                    ("__kod_child_write_stdin", native_child_write_stdin, 2),
                    ("__kod_child_end_stdin", native_child_end_stdin, 1),
                    ("__kod_child_kill", native_child_kill, 2),
                    ("__kod_child_poll_events", native_child_poll_events, 0),
                    ("__kod_transpile_ts", native_transpile_ts, 2),
                    ("__kod_register_source_map", native_register_source_map, 2),
                    ("__kod_resolve_ts_location", native_resolve_ts_location, 3),
                    ("__kod_report_test_result", native_report_test_result, 3),
                    ("__kod_worker_get_context", native_worker_get_context, 0),
                    ("__kod_worker_spawn", native_worker_spawn, 2),
                    (
                        "__kod_worker_post_to_worker",
                        native_worker_post_to_worker,
                        2,
                    ),
                    (
                        "__kod_worker_post_to_parent",
                        native_worker_post_to_parent,
                        1,
                    ),
                    ("__kod_worker_poll_events", native_worker_poll_events, 0),
                    ("__kod_worker_poll_inbox", native_worker_poll_inbox, 0),
                    ("__kod_worker_terminate", native_worker_terminate, 1),
                    ("__kod_worker_is_terminated", native_worker_is_terminated, 0),
                    ("__kod_sqlite_open", native_sqlite_open, 1),
                    ("__kod_sqlite_close", native_sqlite_close, 1),
                    ("__kod_sqlite_exec", native_sqlite_exec, 2),
                    ("__kod_sqlite_run", native_sqlite_run, 3),
                    ("__kod_sqlite_get", native_sqlite_get, 3),
                    ("__kod_sqlite_all", native_sqlite_all, 3),
                ];

                for &(name, func, nargs) in native_funcs.iter() {
                    let cname = CString::new(name)
                        .map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
                    let defined = JS_DefineFunction(
                        realm_cx,
                        global.handle(),
                        cname.as_ptr(),
                        Some(func),
                        nargs,
                        0,
                    );
                    if defined.is_null() {
                        JS_ClearPendingException(raw_cx);
                        return Err(CoreError::EngineInit(format!(
                            "Failed to register native binding '{}'",
                            name
                        )));
                    }
                }
            }

            rooted!(in(raw_cx) let mut rval = mozjs::jsval::UndefinedValue());

            // Initialize standard JS environment prelude (console, performance, timers, loader, etc.)
            let prelude = format!(
                r#"
                const formatArg = (a) => {{
                    if (a instanceof Error) return (a.name || 'Error') + ': ' + (a.message || '') + '\n' + (a.stack || '');
                    if (typeof a === 'object' && a !== null) {{
                        try {{ return JSON.stringify(a); }} catch (_) {{ return String(a); }}
                    }}
                    return a;
                }};
                globalThis.console = {{
                    log: (...args) => print(...args.map(formatArg)),
                    error: (...args) => __kod_stderr_write(args.map((a) => String(formatArg(a))).join(' ') + '\n'),
                    warn: (...args) => __kod_stderr_write(args.map((a) => String(formatArg(a))).join(' ') + '\n'),
                    info: (...args) => print(...args.map(formatArg))
                }};
                globalThis.performance = {{ now: () => __kod_now() }};

                let __timer_counter = 0;
                const __active_timers = new Map();
                globalThis.__kod_active_http_servers = new Map();

                globalThis.__kod_register_http_server = (id, server) => {{
                    globalThis.__kod_active_http_servers.set(id, server);
                }};

                globalThis.__kod_unregister_http_server = (id) => {{
                    globalThis.__kod_active_http_servers.delete(id);
                }};

                globalThis.__kod_dispatch_unhandled_rejection = (reason, promise) => {{
                    if (
                        globalThis.process &&
                        typeof globalThis.process.listenerCount === 'function' &&
                        globalThis.process.listenerCount('unhandledRejection') > 0
                    ) {{
                        globalThis.process.emit('unhandledRejection', reason, promise);
                        return true;
                    }}
                    return false;
                }};

                const __alsBind = (fn) => (typeof globalThis.__kod_als_wrap === 'function' ? globalThis.__kod_als_wrap(fn) : fn);

                globalThis.setTimeout = (callback, delay = 0, ...args) => {{
                    const id = ++__timer_counter;
                    const targetTime = __kod_now() + Math.max(0, Number(delay) || 0);
                    __active_timers.set(id, {{ callback: __alsBind(() => callback(...args)), targetTime }});
                    return id;
                }};

                globalThis.clearTimeout = (id) => {{
                    __active_timers.delete(id);
                }};

                globalThis.setImmediate = (callback, ...args) => {{
                    const id = ++__timer_counter;
                    __active_timers.set(id, {{ callback: __alsBind(() => callback(...args)), targetTime: 0 }});
                    return id;
                }};

                globalThis.clearImmediate = (id) => {{
                    __active_timers.delete(id);
                }};

                globalThis.setInterval = (callback, delay = 0, ...args) => {{
                    const id = ++__timer_counter;
                    const interval = Math.max(1, Number(delay) || 0);
                    const boundCb = __alsBind(() => callback(...args));
                    const runner = () => {{
                        try {{
                            boundCb();
                        }} finally {{
                            if (__active_timers.has(id)) {{
                                __active_timers.set(id, {{
                                    callback: runner,
                                    targetTime: __kod_now() + interval
                                }});
                            }}
                        }}
                    }};
                    __active_timers.set(id, {{
                        callback: runner,
                        targetTime: __kod_now() + interval
                    }});
                    return id;
                }};

                globalThis.clearInterval = (id) => {{
                    __active_timers.delete(id);
                }};

                globalThis.__kod_step_event_loop = () => {{
                    const dispatchUncaught = (err) => {{
                        if (
                            globalThis.process &&
                            typeof globalThis.process.listenerCount === 'function' &&
                            globalThis.process.listenerCount('uncaughtException') > 0
                        ) {{
                            globalThis.process.emit('uncaughtException', err, 'uncaughtException');
                        }} else {{
                            throw err;
                        }}
                    }};
                    const now = __kod_now();
                    const ready = [];
                    for (const [id, timer] of __active_timers.entries()) {{
                        if (now >= timer.targetTime) {{
                            ready.push([id, timer.callback]);
                        }}
                    }}
                    for (const [id, cb] of ready) {{
                        __active_timers.delete(id);
                        try {{
                            cb();
                        }} catch (err) {{
                            dispatchUncaught(err);
                        }}
                    }}

                    if (typeof __kod_napi_poll_async_work === 'function') {{
                        try {{
                            __kod_napi_poll_async_work();
                        }} catch (err) {{
                            dispatchUncaught(err);
                        }}
                    }}

                    if (typeof __kod_fs_poll_events === 'function' && globalThis.__kod_fs_callbacks && globalThis.__kod_fs_callbacks.size > 0) {{
                        const rawFs = __kod_fs_poll_events();
                        if (rawFs && rawFs !== '[]') {{
                            const fsEvents = JSON.parse(rawFs);
                            for (const ev of fsEvents) {{
                                const cb = globalThis.__kod_fs_callbacks.get(ev.id);
                                globalThis.__kod_fs_callbacks.delete(ev.id);
                                if (cb) {{
                                    try {{
                                        cb(ev);
                                    }} catch (err) {{
                                        dispatchUncaught(err);
                                    }}
                                }}
                            }}
                        }}
                    }}

                    if (typeof __kod_http_poll_requests === 'function' && globalThis.__kod_active_http_servers.size > 0) {{
                        const raw = __kod_http_poll_requests();
                        if (raw && raw !== '[]') {{
                            try {{
                                const events = JSON.parse(raw);
                                for (const item of events) {{
                                    if (item.type === 'request' || !item.type) {{
                                        const server = globalThis.__kod_active_http_servers.get(item.server_id);
                                        if (server) {{
                                            if (typeof server._handleEvent === 'function') {{
                                                server._handleEvent(item);
                                            }} else {{
                                                server._handleRequest(item);
                                            }}
                                        }}
                                    }} else {{
                                        const active = globalThis.__kod_active_http_requests && globalThis.__kod_active_http_requests.get(item.id);
                                        if (active && active.server && typeof active.server._handleEvent === 'function') {{
                                            active.server._handleEvent(item);
                                        }} else if (item.chunk_id && typeof __kod_http_take_bytes === 'function') {{
                                            __kod_http_take_bytes(item.chunk_id);
                                        }}
                                    }}
                                }}
                            }} catch (err) {{
                                console.error('HTTP dispatch error:', err);
                            }}
                        }}
                    }}

                    if (typeof __kod_http_poll_client_responses === 'function' && globalThis.__pending_client_requests && globalThis.__pending_client_requests.size > 0) {{
                        const rawClient = __kod_http_poll_client_responses();
                        if (rawClient && rawClient !== '[]') {{
                            try {{
                                const clientItems = JSON.parse(rawClient);
                                for (const item of clientItems) {{
                                    globalThis.__kod_dispatch_client_response(item);
                                }}
                            }} catch (e) {{
                                console.error('HTTP client dispatch error:', e);
                            }}
                        }}
                    }}

                    if (typeof __kod_h2_poll_requests === 'function' && globalThis.__active_h2_servers && globalThis.__active_h2_servers.size > 0) {{
                        const rawH2Req = __kod_h2_poll_requests();
                        if (rawH2Req && rawH2Req !== '[]') {{
                            try {{
                                const h2Requests = JSON.parse(rawH2Req);
                                for (const item of h2Requests) {{
                                    const server = globalThis.__active_h2_servers.get(item.server_id);
                                    if (server) {{
                                        server._handleRequest(item);
                                    }}
                                }}
                            }} catch (e) {{
                                console.error('HTTP/2 server dispatch error:', e);
                            }}
                        }}
                    }}

                    if (typeof __kod_h2_poll_client_events === 'function' && globalThis.__active_h2_sessions && globalThis.__active_h2_sessions.size > 0) {{
                        const rawH2Ev = __kod_h2_poll_client_events();
                        if (rawH2Ev && rawH2Ev !== '[]') {{
                            try {{
                                const h2Events = JSON.parse(rawH2Ev);
                                for (const ev of h2Events) {{
                                    const sess = globalThis.__active_h2_sessions.get(ev.session_id);
                                    if (sess) {{
                                        sess._handleEvent(ev);
                                    }}
                                }}
                            }} catch (e) {{
                                console.error('HTTP/2 client dispatch error:', e);
                            }}
                        }}
                    }}

                    if (typeof __kod_net_poll_events === 'function' && ((globalThis.__active_net_servers && globalThis.__active_net_servers.size > 0) || (globalThis.__active_net_sockets && globalThis.__active_net_sockets.size > 0))) {{
                        const rawNet = __kod_net_poll_events();
                        if (rawNet && rawNet !== '[]') {{
                            try {{
                                const netEvents = JSON.parse(rawNet);
                                for (const ev of netEvents) {{
                                    if (ev.type === 'connection') {{
                                        const server = globalThis.__active_net_servers.get(ev.server_id);
                                        if (server) {{
                                            const netMod = globalThis.require ? globalThis.require('net') : null;
                                            if (netMod) {{
                                                const sock = new netMod.Socket({{
                                                    socketId: ev.socket_id,
                                                    remoteAddress: ev.remote_addr,
                                                    remotePort: ev.remote_port
                                                }});
                                                server.emit('connection', sock);
                                            }}
                                        }}
                                    }} else if (ev.type === 'connect') {{
                                        const sock = globalThis.__active_net_sockets.get(ev.socket_id);
                                        if (sock) {{
                                            sock.connecting = false;
                                            sock.emit('connect');
                                        }}
                                    }} else if (ev.type === 'data') {{
                                        const sock = globalThis.__active_net_sockets.get(ev.socket_id);
                                        if (sock) {{
                                            const buf = typeof Buffer !== 'undefined' ? Buffer.from(ev.data_hex, 'hex') : ev.data_hex;
                                            sock.bytesRead += buf.length;
                                            sock.emit('data', buf);
                                        }}
                                    }} else if (ev.type === 'drain') {{
                                        const sock = globalThis.__active_net_sockets.get(ev.socket_id);
                                        if (sock) {{
                                            sock.emit('drain');
                                        }}
                                    }} else if (ev.type === 'close') {{
                                        const sock = globalThis.__active_net_sockets.get(ev.socket_id);
                                        if (sock) {{
                                            globalThis.__active_net_sockets.delete(ev.socket_id);
                                            sock.emit('close');
                                        }}
                                    }} else if (ev.type === 'error') {{
                                        const sock = globalThis.__active_net_sockets.get(ev.socket_id);
                                        if (sock) {{
                                            sock.emit('error', new Error(ev.error));
                                        }}
                                    }}
                                }}
                            }} catch (e) {{
                                console.error('Net dispatch error:', e);
                            }}
                        }}
                    }}

                    if (typeof __kod_dgram_poll_events === 'function' && globalThis.__active_dgram_sockets && globalThis.__active_dgram_sockets.size > 0) {{
                        const rawDgram = __kod_dgram_poll_events();
                        if (rawDgram && rawDgram !== '[]') {{
                            try {{
                                const dgramEvents = JSON.parse(rawDgram);
                                for (const ev of dgramEvents) {{
                                    if (ev.type === 'message') {{
                                        const sock = globalThis.__active_dgram_sockets.get(ev.id);
                                        if (sock && !sock._closed) {{
                                            const buf = typeof Buffer !== 'undefined' ? Buffer.from(ev.data_hex, 'hex') : ev.data_hex;
                                            sock.emit('message', buf, ev.rinfo);
                                        }}
                                    }} else if (ev.type === 'error') {{
                                        const sock = globalThis.__active_dgram_sockets.get(ev.id);
                                        if (sock && !sock._closed) {{
                                            sock.emit('error', new Error(ev.error));
                                        }}
                                    }}
                                }}
                            }} catch (e) {{
                                console.error('Dgram dispatch error:', e);
                            }}
                        }}
                    }}

                    if (typeof __kod_tls_poll_events === 'function' && ((globalThis.__active_tls_servers && globalThis.__active_tls_servers.size > 0) || (globalThis.__active_tls_sockets && globalThis.__active_tls_sockets.size > 0))) {{
                        const rawTls = __kod_tls_poll_events();
                        if (rawTls && rawTls !== '[]') {{
                            try {{
                                const tlsEvents = JSON.parse(rawTls);
                                for (const ev of tlsEvents) {{
                                    if (ev.type === 'secureConnection') {{
                                        const server = globalThis.__active_tls_servers.get(ev.server_id);
                                        if (server) {{
                                            const tlsMod = globalThis.require ? globalThis.require('tls') : null;
                                            if (tlsMod) {{
                                                const sock = new tlsMod.TLSSocket({{
                                                    socketId: ev.socket_id,
                                                    remoteAddress: ev.remote_addr,
                                                    remotePort: ev.remote_port,
                                                    authorized: true
                                                }});
                                                server.emit('secureConnection', sock);
                                            }}
                                        }}
                                    }} else if (ev.type === 'secureConnect') {{
                                        const sock = globalThis.__active_tls_sockets.get(ev.socket_id);
                                        if (sock) {{
                                            sock.connecting = false;
                                            sock.authorized = true;
                                            sock.emit('secureConnect');
                                        }}
                                    }} else if (ev.type === 'data') {{
                                        const sock = globalThis.__active_tls_sockets.get(ev.socket_id);
                                        if (sock) {{
                                            const buf = typeof Buffer !== 'undefined' ? Buffer.from(ev.data_hex, 'hex') : ev.data_hex;
                                            sock.bytesRead += buf.length;
                                            sock.emit('data', buf);
                                        }}
                                    }} else if (ev.type === 'drain') {{
                                        const sock = globalThis.__active_tls_sockets.get(ev.socket_id);
                                        if (sock) {{
                                            sock.emit('drain');
                                        }}
                                    }} else if (ev.type === 'end') {{
                                        const sock = globalThis.__active_tls_sockets.get(ev.socket_id);
                                        if (sock) {{
                                            sock.emit('end');
                                        }}
                                    }} else if (ev.type === 'close') {{
                                        const sock = globalThis.__active_tls_sockets.get(ev.socket_id);
                                        if (sock) {{
                                            globalThis.__active_tls_sockets.delete(ev.socket_id);
                                            sock.emit('close');
                                        }}
                                    }} else if (ev.type === 'error') {{
                                        const sock = globalThis.__active_tls_sockets.get(ev.socket_id);
                                        if (sock) {{
                                            sock.emit('error', new Error(ev.error));
                                        }}
                                    }}
                                }}
                            }} catch (e) {{
                                console.error('TLS dispatch error:', e);
                            }}
                        }}
                    }}

                    if (typeof __kod_child_poll_events === 'function' && globalThis.__active_child_processes && globalThis.__active_child_processes.size > 0) {{
                        const rawChild = __kod_child_poll_events();
                        if (rawChild && rawChild !== '[]') {{
                            try {{
                                const childEvents = JSON.parse(rawChild);
                                for (const ev of childEvents) {{
                                    const child = globalThis.__active_child_processes.get(ev.id);
                                    if (!child) continue;
                                    if (ev.type === 'stdout') {{
                                        const buf = typeof Buffer !== 'undefined' ? Buffer.from(ev.data_hex, 'hex') : ev.data_hex;
                                        child.stdout.push(buf);
                                    }} else if (ev.type === 'stdout_end') {{
                                        child.stdout.push(null);
                                    }} else if (ev.type === 'stderr') {{
                                        const buf = typeof Buffer !== 'undefined' ? Buffer.from(ev.data_hex, 'hex') : ev.data_hex;
                                        child.stderr.push(buf);
                                    }} else if (ev.type === 'stderr_end') {{
                                        child.stderr.push(null);
                                    }} else if (ev.type === 'error') {{
                                        child.emit('error', new Error(ev.error));
                                    }} else if (ev.type === 'exit') {{
                                        child.exitCode = ev.code;
                                        child.signalCode = ev.signal;
                                        child.emit('exit', ev.code, ev.signal);
                                    }} else if (ev.type === 'close') {{
                                        globalThis.__active_child_processes.delete(ev.id);
                                        child.emit('close', ev.code, ev.signal);
                                    }}
                                }}
                            }} catch (e) {{
                                console.error('Child process dispatch error:', e);
                            }}
                        }}
                    }}

                    if (typeof __kod_ws_poll_events === 'function' && ((globalThis.__active_ws_sockets && globalThis.__active_ws_sockets.size > 0) || (globalThis.__active_ws_servers && globalThis.__active_ws_servers.size > 0))) {{
                        const rawWs = __kod_ws_poll_events();
                        if (rawWs && rawWs !== '[]') {{
                            try {{
                                const wsEvents = JSON.parse(rawWs);
                                for (const ev of wsEvents) {{
                                    if (ev.type === 'server_connection') {{
                                        const server = globalThis.__active_ws_servers.get(ev.server_id);
                                        if (server) {{
                                            server._handleConnection(ev.socket_id, ev.remote_addr);
                                        }}
                                    }} else if (ev.type === 'open') {{
                                        const ws = globalThis.__active_ws_sockets.get(ev.id);
                                        if (ws) ws._handleOpen(ev.protocol);
                                    }} else if (ev.type === 'message') {{
                                        const ws = globalThis.__active_ws_sockets.get(ev.id);
                                        if (ws) ws._handleMessage(ev.is_binary, ev.data);
                                    }} else if (ev.type === 'error') {{
                                        const ws = globalThis.__active_ws_sockets.get(ev.id);
                                        if (ws) ws._handleError(ev.error);
                                    }} else if (ev.type === 'close') {{
                                        const ws = globalThis.__active_ws_sockets.get(ev.id);
                                        if (ws) ws._handleClose(ev.code, ev.reason, ev.was_clean);
                                    }}
                                }}
                            }} catch (e) {{
                                console.error('WebSocket dispatch error:', e);
                            }}
                        }}
                    }}

                    if (typeof __kod_dns_poll_results === 'function' && globalThis.__kod_pending_dns_lookups && globalThis.__kod_pending_dns_lookups.size > 0) {{
                        const rawDns = __kod_dns_poll_results();
                        if (rawDns && rawDns !== '[]') {{
                            try {{
                                const dnsEvents = JSON.parse(rawDns);
                                for (const ev of dnsEvents) {{
                                    if (typeof globalThis.__kod_dispatch_dns_result === 'function') {{
                                        globalThis.__kod_dispatch_dns_result(ev);
                                    }}
                                }}
                            }} catch (e) {{
                                console.error('DNS dispatch error:', e);
                            }}
                        }}
                    }}

                    if (typeof __kod_worker_is_terminated === 'function' && __kod_worker_is_terminated()) {{
                        return -1;
                    }}

                    if (typeof __kod_worker_poll_inbox === 'function' && globalThis.__kod_worker_parent_port && !globalThis.__kod_worker_parent_port._closed) {{
                        const rawInbox = __kod_worker_poll_inbox();
                        if (rawInbox && rawInbox !== '[]') {{
                            try {{
                                const msgs = JSON.parse(rawInbox);
                                for (const msg of msgs) {{
                                    globalThis.__kod_worker_parent_port.emit('message', msg);
                                }}
                            }} catch (e) {{
                                console.error('Worker inbox dispatch error:', e);
                            }}
                        }}
                    }}

                    if (typeof __kod_worker_poll_events === 'function' && globalThis.__active_workers && globalThis.__active_workers.size > 0) {{
                        const rawWorkers = __kod_worker_poll_events();
                        if (rawWorkers && rawWorkers !== '[]') {{
                            try {{
                                const workerEvents = JSON.parse(rawWorkers);
                                for (const ev of workerEvents) {{
                                    const w = globalThis.__active_workers.get(ev.id);
                                    if (!w) continue;
                                    if (ev.type === 'message') {{
                                        let parsed = null;
                                        try {{ parsed = JSON.parse(ev.data_json); }} catch (_) {{ parsed = ev.data_json; }}
                                        w.emit('message', parsed);
                                    }} else if (ev.type === 'error') {{
                                        w.emit('error', new Error(ev.error));
                                    }} else if (ev.type === 'exit') {{
                                        w._exited = true;
                                        globalThis.__active_workers.delete(ev.id);
                                        w.emit('exit', ev.code);
                                    }}
                                }}
                            }} catch (e) {{
                                console.error('Worker event dispatch error:', e);
                            }}
                        }}
                    }}

                    const hasWork = __kod_has_async_work();
                    const hasTimers = __active_timers.size > 0;

                    if (!hasTimers && !hasWork) return -1;
                    if (!hasTimers && hasWork) return 5;

                    let minDelay = Infinity;
                    for (const timer of __active_timers.values()) {{
                        const d = timer.targetTime - now;
                        if (d < minDelay) minDelay = d;
                    }}
                    return Math.max(0, Math.min(minDelay, hasWork ? 5 : minDelay));
                }};

                function __kod_has_async_work() {{
                    const hasServers = globalThis.__kod_active_http_servers.size > 0;
                    const hasClients = globalThis.__pending_client_requests && globalThis.__pending_client_requests.size > 0;
                    const hasH2Servers = globalThis.__active_h2_servers && globalThis.__active_h2_servers.size > 0;
                    const hasH2Sessions = globalThis.__active_h2_sessions && globalThis.__active_h2_sessions.size > 0;
                    const hasNetServers = globalThis.__active_net_servers && globalThis.__active_net_servers.size > 0;
                    const hasNetSockets = globalThis.__active_net_sockets && globalThis.__active_net_sockets.size > 0;
                    const hasTlsServers = globalThis.__active_tls_servers && globalThis.__active_tls_servers.size > 0;
                    const hasTlsSockets = globalThis.__active_tls_sockets && globalThis.__active_tls_sockets.size > 0;
                    const hasWsSockets = globalThis.__active_ws_sockets && globalThis.__active_ws_sockets.size > 0;
                    const hasWsServers = globalThis.__active_ws_servers && globalThis.__active_ws_servers.size > 0;
                    let hasChildren = false;
                    if (globalThis.__active_child_processes && globalThis.__active_child_processes.size > 0) {{
                        for (const ch of globalThis.__active_child_processes.values()) {{
                            if (ch._ref !== false) {{
                                hasChildren = true;
                                break;
                            }}
                        }}
                    }}
                    let hasWorkers = false;
                    if (globalThis.__active_workers && globalThis.__active_workers.size > 0) {{
                        for (const w of globalThis.__active_workers.values()) {{
                            if (w._ref !== false && !w._exited) {{
                                hasWorkers = true;
                                break;
                            }}
                        }}
                    }}
                    const hasParentPort = Boolean(
                        globalThis.__kod_worker_parent_port &&
                        !globalThis.__kod_worker_parent_port._closed &&
                        globalThis.__kod_worker_parent_port.listenerCount('message') > 0 &&
                        !(typeof __kod_worker_is_terminated === 'function' && __kod_worker_is_terminated())
                    );
                    let hasDgramSockets = false;
                    if (globalThis.__active_dgram_sockets && globalThis.__active_dgram_sockets.size > 0) {{
                        for (const d of globalThis.__active_dgram_sockets.values()) {{
                            if (d._ref !== false && !d._closed) {{
                                hasDgramSockets = true;
                                break;
                            }}
                        }}
                    }}
                    const hasNapiAsync = typeof __kod_napi_has_async_work === 'function' && __kod_napi_has_async_work();
                    const hasFsAsync = (globalThis.__kod_fs_callbacks && globalThis.__kod_fs_callbacks.size > 0) || (typeof __kod_fs_has_pending === 'function' && __kod_fs_has_pending());
                    const hasDnsAsync = (globalThis.__kod_pending_dns_lookups && globalThis.__kod_pending_dns_lookups.size > 0) || (typeof __kod_dns_has_pending === 'function' && __kod_dns_has_pending());
                    return hasServers || hasClients || hasH2Servers || hasH2Sessions || hasNetServers || hasNetSockets || hasDgramSockets || hasTlsServers || hasTlsSockets || hasWsSockets || hasWsServers || hasChildren || hasWorkers || hasParentPort || hasNapiAsync || hasFsAsync || hasDnsAsync;
                }}

                globalThis.__kod_has_pending_work = () => !(typeof __kod_worker_is_terminated === 'function' && __kod_worker_is_terminated()) && ((typeof __kod_has_pending_next_ticks === 'function' && __kod_has_pending_next_ticks()) || __active_timers.size > 0 || __kod_has_async_work());

                globalThis.__kod_builtin_path = {:?};
                globalThis.__kod_builtin_events = {:?};
                globalThis.__kod_builtin_fs = {:?};
                globalThis.__kod_builtin_buffer = {:?};
                globalThis.__kod_builtin_util = {:?};
                globalThis.__kod_builtin_os = {:?};
                globalThis.__kod_builtin_http = {:?};
                globalThis.__kod_builtin_https = {:?};
                globalThis.__kod_builtin_crypto = {:?};
                globalThis.__kod_builtin_zlib = {:?};
                globalThis.__kod_builtin_net = {:?};
                globalThis.__kod_builtin_dgram = {:?};
                globalThis.__kod_builtin_tls = {:?};
                globalThis.__kod_builtin_stream = {:?};
                globalThis.__kod_builtin_dns = {:?};
                globalThis.__kod_builtin_url = {:?};
                globalThis.__kod_builtin_string_decoder = {:?};
                globalThis.__kod_builtin_querystring = {:?};
                globalThis.__kod_builtin_tty = {:?};
                globalThis.__kod_builtin_assert = {:?};
                globalThis.__kod_builtin_diagnostics_channel = {:?};
                globalThis.__kod_builtin_child_process = {:?};
                globalThis.__kod_builtin_async_hooks = {:?};
                globalThis.__kod_builtin_test = {:?};
                globalThis.__kod_builtin_streams_web = {:?};
                globalThis.__kod_builtin_web = {:?};
                globalThis.__kod_builtin_websocket = {:?};
                globalThis.__kod_builtin_worker_threads = {:?};
                globalThis.__kod_builtin_sqlite = {:?};
                globalThis.__kod_builtin_perf_hooks = {:?};
                globalThis.__kod_builtin_readline = {:?};
                globalThis.__kod_builtin_vm = {:?};
                globalThis.__kod_builtin_cluster = {:?};
                globalThis.__kod_builtin_http2 = {:?};
                {}
                globalThis.__kod_esm_cache = Object.create(null);
                globalThis.__kod_get_cjs_export_keys = function(id) {{
                  const m = globalThis.require(id);
                  if (m === null || (typeof m !== 'object' && typeof m !== 'function')) return '[]';
                  const identRe = /^[A-Za-z_$][A-Za-z0-9_$]*$/;
                  const reserved = new Set([
                    'await', 'break', 'case', 'catch', 'class', 'const', 'continue', 'debugger',
                    'default', 'delete', 'do', 'else', 'enum', 'export', 'extends', 'false',
                    'finally', 'for', 'function', 'if', 'implements', 'import', 'in',
                    'instanceof', 'interface', 'let', 'new', 'null', 'package', 'private',
                    'protected', 'public', 'return', 'static', 'super', 'switch', 'this',
                    'throw', 'true', 'try', 'typeof', 'var', 'void', 'while', 'with', 'yield'
                  ]);
                  const keys = Object.keys(m).filter(k => identRe.test(k) && !reserved.has(k));
                  return JSON.stringify(keys);
                }};
                "#,
                PATH_JS,
                EVENTS_JS,
                FS_JS,
                BUFFER_JS,
                UTIL_JS,
                OS_JS,
                HTTP_JS,
                HTTPS_JS,
                CRYPTO_JS,
                ZLIB_JS,
                NET_JS,
                DGRAM_JS,
                TLS_JS,
                STREAM_JS,
                DNS_JS,
                URL_JS,
                STRING_DECODER_JS,
                QUERYSTRING_JS,
                TTY_JS,
                ASSERT_JS,
                DIAGNOSTICS_CHANNEL_JS,
                CHILD_PROCESS_JS,
                ASYNC_HOOKS_JS,
                TEST_RUNNER_JS,
                STREAMS_WEB_JS,
                WEB_JS,
                WEBSOCKET_JS,
                WORKER_THREADS_JS,
                SQLITE_JS,
                PERF_HOOKS_JS,
                READLINE_JS,
                VM_JS,
                CLUSTER_JS,
                HTTP2_JS,
                LOADER_JS
            );
            let prelude_opts = CompileOptionsWrapper::new(
                cx,
                CString::new("<prelude>").map_err(|e| CoreError::ExecutionFailed(e.to_string()))?,
                1,
            );
            if evaluate_script(
                cx,
                global.handle(),
                &prelude,
                rval.handle_mut(),
                prelude_opts,
            )
            .is_err()
            {
                let detail = take_and_format_pending_exception(cx, global.handle())
                    .unwrap_or_else(|| "Runtime prelude evaluation failed".to_string());
                eprintln!("{}", detail);
                return Err(CoreError::EngineInit(format!(
                    "Runtime prelude failed: {}",
                    detail
                )));
            }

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

            let clean_filename = esm::strip_esm_prefix(filename);
            let effective_source: std::borrow::Cow<'_, str> =
                if ts::is_typescript_file(clean_filename) {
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
            let mut esm_eval_promise: Option<*mut jsapi::JSObject> = None;
            rooted!(in(raw_cx) let mut esm_eval_promise_root = ptr::null_mut::<jsapi::JSObject>());

            if is_esm {
                match esm::start_esm_entry(cx, global.handle(), &effective_source, filename) {
                    Ok(p) => {
                        if let Some(ptr) = p {
                            esm_eval_promise_root.set(ptr);
                            esm_eval_promise = Some(ptr);
                        }
                    }
                    Err(err) => {
                        let detail = take_and_format_pending_exception(cx, global.handle())
                            .map(|ex| format!("{}\n{}", err, ex))
                            .unwrap_or_else(|| err.to_string());
                        eprintln!("{}", detail);
                        return Err(CoreError::ExecutionFailed(detail));
                    }
                }
                run_jobs_current_global(cx);
                check_microtask_and_rejections(cx, global.handle())?;
            } else {
                let c_filename = CString::new(filename)
                    .map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
                let options = CompileOptionsWrapper::new(cx, c_filename, 0);

                let abs_path = std::fs::canonicalize(filename)
                    .unwrap_or_else(|_| Path::new(filename).to_path_buf());
                let filename_str = abs_path.display().to_string();
                let dirname_str = abs_path
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| ".".to_string());

                let wrapped_source = format!(
                    "(function() {{ const __filename = {:?}; const __dirname = {:?}; const module = {{ exports: {{}}, id: __filename, filename: __filename, path: __dirname, loaded: false, children: [] }}; const exports = module.exports; const localRequire = globalThis.createRequire ? globalThis.createRequire(__dirname, module) : globalThis.require; module.require = localRequire; if (typeof globalThis.__kod_set_main_module === 'function') globalThis.__kod_set_main_module(module); (function(exports, require, module, __filename, __dirname) {{\n{}\n  }})(exports, localRequire, module, __filename, __dirname); module.loaded = true; return module.exports; }})()",
                    filename_str, dirname_str, effective_source
                );

                let r = evaluate_script(
                    cx,
                    global.handle(),
                    &wrapped_source,
                    rval.handle_mut(),
                    options,
                );
                if r.is_err() {
                    if worker::is_worker_terminated() {
                        jsapi::JS_ClearPendingException(raw_cx);
                        return Ok(JsResult::Undefined);
                    }
                    let detail = take_and_format_pending_exception(cx, global.handle())
                        .unwrap_or_else(|| format!("Script evaluation failed in '{}'", filename));
                    eprintln!("{}", detail);
                    return Err(CoreError::ExecutionFailed(detail));
                }
                run_jobs_current_global(cx);
                if let Some(detail) = take_and_format_pending_exception(cx, global.handle()) {
                    eprintln!("{}", detail);
                    return Err(CoreError::ExecutionFailed(detail));
                }
                check_microtask_and_rejections(cx, global.handle())?;
            }

            // Drive Event Loop while there are active pending timers
            loop {
                run_jobs_current_global(cx);
                check_microtask_and_rejections(cx, global.handle())?;
                rooted!(in(raw_cx) let mut step_rval = UndefinedValue());
                let tick_start = Instant::now();
                eval_internal_step(
                    cx,
                    global.handle(),
                    "__kod_step_event_loop();",
                    "<loop>",
                    step_rval.handle_mut(),
                )?;
                run_jobs_current_global(cx);
                check_microtask_and_rejections(cx, global.handle())?;
                let tick_lag = tick_start.elapsed();
                if self.config.enable_tuner {
                    http::SUPERVISOR.record_tick(tick_lag);
                }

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
                    eval_internal_step(
                        cx,
                        global.handle(),
                        "__kod_has_pending_work();",
                        "<work_check>",
                        has_work_rval.handle_mut(),
                    )?;
                    let has_more =
                        has_work_rval.get().is_boolean() && has_work_rval.get().to_boolean();
                    if !has_more {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                    continue;
                }

                let sleep_ms = (delay_ms.ceil() as u64).clamp(1, 50);
                std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
            }

            if is_esm {
                let eval_ptr = if !esm_eval_promise_root.get().is_null() {
                    Some(esm_eval_promise_root.get())
                } else {
                    None
                };
                let _ = esm_eval_promise;
                if let Err(err) =
                    esm::finish_esm_evaluation(cx, global.handle(), eval_ptr, filename)
                {
                    let detail = take_and_format_pending_exception(cx, global.handle())
                        .map(|ex| format!("{}\n{}", err, ex))
                        .unwrap_or_else(|| err.to_string());
                    eprintln!("{}", detail);
                    return Err(CoreError::ExecutionFailed(detail));
                }
            }

            let val = rval.get();
            if val.is_int32() {
                Ok(JsResult::Int32(val.to_int32()))
            } else if val.is_double() {
                Ok(JsResult::Double(val.to_double()))
            } else if val.is_boolean() {
                Ok(JsResult::Boolean(val.to_boolean()))
            } else if val.is_null() {
                Ok(JsResult::Null)
            } else if val.is_undefined() {
                Ok(JsResult::Undefined)
            } else {
                Ok(JsResult::Other)
            }
        }
    }

    pub fn config(&self) -> &RuntimeConfig {
        &self.config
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
                "import { Database } from 'node:sqlite'; const db = new Database(':memory:'); db.exec('CREATE TABLE t (x INT);'); db.prepare('INSERT INTO t VALUES (?)').run(42); const row = db.prepare('SELECT x FROM t').get(); if (row.x !== 42) throw new Error('sqlite fail'); db.close();",
                "test_esm.mjs",
            )
            .expect("ESM script should execute");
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
}
