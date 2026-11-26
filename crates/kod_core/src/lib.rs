//! KodKodJS Core Runtime
//!
//! Provides SpiderMonkey isolate lifecycle management, JS execution context,
//! and event loop abstractions via `mozjs`.

use mozjs::context::JSContext;
use mozjs::conversions::jsstr_to_string;
use mozjs::jsapi::{
    self, JS_CallArgsFromVp, JS_NewGlobalObject, OnNewGlobalHookOption,
};
use mozjs::jsval::{DoubleValue, Int32Value, JSVal, UndefinedValue};
use mozjs::realm::AutoRealm;
use mozjs::rooted;
use mozjs::rust::wrappers2::JS_DefineFunction;
use mozjs::rust::{
    evaluate_script, CompileOptionsWrapper, JSEngine, RealmOptions, Runtime as MozRuntime,
    SIMPLE_GLOBAL_CLASS,
};
use std::ffi::CString;
use std::ptr::{self, NonNull};
use std::sync::OnceLock;
use std::time::Instant;
use thiserror::Error;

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
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            max_heap_bytes: None,
            enable_jit: true,
        }
    }
}

pub struct Runtime {
    moz_runtime: MozRuntime,
    _engine: JSEngine,
    config: RuntimeConfig,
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

unsafe extern "C" fn native_bench_noop(
    _cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    *vp = UndefinedValue();
    true
}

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

impl Runtime {
    pub fn new(config: RuntimeConfig) -> Result<Self, CoreError> {
        tracing::debug!("Initializing SpiderMonkey JSEngine");
        let engine = JSEngine::init().map_err(|_| {
            CoreError::EngineInit("Failed to initialize SpiderMonkey JSEngine".to_string())
        })?;

        let moz_runtime = MozRuntime::new(engine.handle());
        // UseInternalJobQueues requires active compartment or specific init

        Ok(Self {
            _engine: engine,
            moz_runtime,
            config,
        })
    }

    pub fn execute_script(
        &mut self,
        source: &str,
        filename: &str,
    ) -> Result<JsResult, CoreError> {
        let cx = self.moz_runtime.cx();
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

            if global.get().is_null() {
                return Err(CoreError::NullGlobal);
            }

            {
                let mut realm = AutoRealm::new_from_handle(cx, global.handle());
                let realm_cx = &mut realm;

                let print_name = CString::new("print").map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
                JS_DefineFunction(
                    realm_cx,
                    global.handle(),
                    print_name.as_ptr(),
                    Some(native_print),
                    1,
                    0,
                );

                let now_name = CString::new("__kod_now").map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
                JS_DefineFunction(
                    realm_cx,
                    global.handle(),
                    now_name.as_ptr(),
                    Some(native_now),
                    0,
                    0,
                );

                let bench_noop_name = CString::new("__kod_bench_noop").map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
                JS_DefineFunction(
                    realm_cx,
                    global.handle(),
                    bench_noop_name.as_ptr(),
                    Some(native_bench_noop),
                    0,
                    0,
                );

                let bench_add_name = CString::new("__kod_bench_add").map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
                JS_DefineFunction(
                    realm_cx,
                    global.handle(),
                    bench_add_name.as_ptr(),
                    Some(native_bench_add),
                    2,
                    0,
                );
            }

            rooted!(in(raw_cx) let mut rval = mozjs::jsval::UndefinedValue());

            // Initialize standard JS environment prelude (console, performance, timers, etc.)
            let prelude = r#"
                globalThis.console = {
                    log: (...args) => print(...args),
                    error: (...args) => print('[ERROR]', ...args),
                    warn: (...args) => print('[WARN]', ...args),
                    info: (...args) => print(...args)
                };
                globalThis.performance = { now: () => __kod_now() };

                let __timer_counter = 0;
                const __active_timers = new Map();

                globalThis.setTimeout = (callback, delay = 0) => {
                    const id = ++__timer_counter;
                    const targetTime = __kod_now() + Math.max(0, Number(delay) || 0);
                    __active_timers.set(id, { callback, targetTime });
                    return id;
                };

                globalThis.clearTimeout = (id) => {
                    __active_timers.delete(id);
                };

                globalThis.__kod_step_event_loop = () => {
                    const now = __kod_now();
                    const ready = [];
                    for (const [id, timer] of __active_timers.entries()) {
                        if (now >= timer.targetTime) {
                            ready.push([id, timer.callback]);
                        }
                    }
                    for (const [id, cb] of ready) {
                        __active_timers.delete(id);
                        try {
                            cb();
                        } catch (err) {
                            console.error(err);
                        }
                    }
                    if (__active_timers.size === 0) return -1;
                    let minDelay = Infinity;
                    for (const timer of __active_timers.values()) {
                        const d = timer.targetTime - now;
                        if (d < minDelay) minDelay = d;
                    }
                    return Math.max(0, minDelay);
                };
            "#;
            let prelude_opts = CompileOptionsWrapper::new(cx, CString::new("<prelude>").map_err(|e| CoreError::ExecutionFailed(e.to_string()))?, 1);
            let _ = evaluate_script(cx, global.handle(), prelude, rval.handle_mut(), prelude_opts);

            let c_filename = CString::new(filename)
                .map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
            let options = CompileOptionsWrapper::new(cx, c_filename, 1);

            let res = evaluate_script(
                cx,
                global.handle(),
                source,
                rval.handle_mut(),
                options,
            );

            // Drive Event Loop while there are active pending timers
            loop {
                rooted!(in(raw_cx) let mut step_rval = UndefinedValue());
                let loop_name = CString::new("<loop>").map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
                let loop_opts = CompileOptionsWrapper::new(cx, loop_name, 1);
                let _ = evaluate_script(cx, global.handle(), "__kod_step_event_loop();", step_rval.handle_mut(), loop_opts);
                let val = step_rval.get();
                let delay_ms = if val.is_double() {
                    val.to_double()
                } else if val.is_int32() {
                    val.to_int32() as f64
                } else {
                    -1.0
                };

                if delay_ms < 0.0 {
                    break;
                }

                let sleep_ms = (delay_ms.ceil() as u64).clamp(1, 50);
                std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
            }

            match res {
                Ok(()) => {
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
                Err(()) => Err(CoreError::ExecutionFailed(format!(
                    "Script evaluation failed in '{}'",
                    filename
                ))),
            }
        }
    }

    pub fn config(&self) -> &RuntimeConfig {
        &self.config
    }
}
