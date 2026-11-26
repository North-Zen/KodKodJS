//! KodkodJS Core Runtime
//!
//! Provides SpiderMonkey isolate lifecycle management, JS execution context,
//! and event loop abstractions via `mozjs`.

use mozjs::jsapi::{
    self, JS_CallArgsFromVp, JS_NewGlobalObject, OnNewGlobalHookOption,
};
use mozjs::jsval::JSVal;
use mozjs::rooted;
use mozjs::realm::AutoRealm;
use mozjs::rust::wrappers2::JS_DefineFunction;
use mozjs::rust::{
    evaluate_script, CompileOptionsWrapper, JSEngine, RealmOptions, Runtime as MozRuntime,
    SIMPLE_GLOBAL_CLASS,
};
use std::ffi::CString;
use std::ptr;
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

unsafe extern "C" fn native_print(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let mut output = Vec::new();

    for i in 0..args.argc_ as usize {
        let arg = *args.argv_.add(i);
        if arg.is_int32() {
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
            }

            rooted!(in(raw_cx) let mut rval = mozjs::jsval::UndefinedValue());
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
