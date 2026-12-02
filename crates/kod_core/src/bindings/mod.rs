//! Native SpiderMonkey FFI bindings organized by domain.

pub(crate) mod crypto_zlib;
pub(crate) mod fs_ops;
pub(crate) mod network;
pub(crate) mod process_stdio;
pub(crate) mod runtime_services;

use std::ffi::CString;
use std::ptr::NonNull;

use mozjs::context::JSContext;
use mozjs::conversions::{jsstr_to_string, ToJSValConvertible};
use mozjs::jsapi::{self, JS_CallArgsFromVp, JS_ClearPendingException};
use mozjs::jsval::{JSVal, NullValue, ObjectValue, UndefinedValue};
use mozjs::rooted;
use mozjs::rust::wrappers2::JS_DefineFunction;

use crate::CoreError;

pub(crate) const PRELUDE_JS: &str = include_str!("../../../../js/prelude.js");
pub(crate) const LOADER_JS: &str = include_str!("../../../../js/loader.js");

pub(crate) type NativeBinding = (
    &'static str,
    unsafe extern "C" fn(*mut jsapi::JSContext, std::os::raw::c_uint, *mut JSVal) -> bool,
    u32,
);

const BUILTIN_SOURCES: &[(&str, &str)] = &[
    ("path", include_str!("../../../../js/path.js")),
    ("events", include_str!("../../../../js/events.js")),
    ("fs", include_str!("../../../../js/fs.js")),
    ("buffer", include_str!("../../../../js/buffer.js")),
    ("util", include_str!("../../../../js/util.js")),
    ("os", include_str!("../../../../js/os.js")),
    ("http", include_str!("../../../../js/http.js")),
    ("https", include_str!("../../../../js/https.js")),
    ("crypto", include_str!("../../../../js/crypto.js")),
    ("zlib", include_str!("../../../../js/zlib.js")),
    ("net", include_str!("../../../../js/net.js")),
    ("dgram", include_str!("../../../../js/dgram.js")),
    ("tls", include_str!("../../../../js/tls.js")),
    ("stream", include_str!("../../../../js/stream.js")),
    ("dns", include_str!("../../../../js/dns.js")),
    ("url", include_str!("../../../../js/url.js")),
    (
        "string_decoder",
        include_str!("../../../../js/string_decoder.js"),
    ),
    ("querystring", include_str!("../../../../js/querystring.js")),
    ("tty", include_str!("../../../../js/tty.js")),
    ("assert", include_str!("../../../../js/assert.js")),
    (
        "diagnostics_channel",
        include_str!("../../../../js/diagnostics_channel.js"),
    ),
    (
        "child_process",
        include_str!("../../../../js/child_process.js"),
    ),
    ("async_hooks", include_str!("../../../../js/async_hooks.js")),
    ("test", include_str!("../../../../js/test_runner.js")),
    ("streams_web", include_str!("../../../../js/streams_web.js")),
    ("web", include_str!("../../../../js/web.js")),
    ("websocket", include_str!("../../../../js/websocket.js")),
    (
        "worker_threads",
        include_str!("../../../../js/worker_threads.js"),
    ),
    #[cfg(feature = "sqlite")]
    ("sqlite", include_str!("../../../../js/sqlite.js")),
    ("perf_hooks", include_str!("../../../../js/perf_hooks.js")),
    ("readline", include_str!("../../../../js/readline.js")),
    ("vm", include_str!("../../../../js/vm.js")),
    ("cluster", include_str!("../../../../js/cluster.js")),
    ("http2", include_str!("../../../../js/http2.js")),
];

pub(crate) unsafe fn register_native_bindings(
    cx: &mut JSContext,
    global: mozjs::gc::HandleObject,
    raw_cx: *mut jsapi::JSContext,
) -> Result<(), CoreError> {
    let mut bindings: Vec<NativeBinding> =
        vec![("__kod_get_builtin_source", native_get_builtin_source, 1)];
    bindings.extend(process_stdio::native_bindings());
    bindings.extend(fs_ops::native_bindings());
    bindings.extend(network::native_bindings());
    bindings.extend(crypto_zlib::native_bindings());
    bindings.extend(runtime_services::native_bindings());

    for &(name, func, nargs) in &bindings {
        let cname = CString::new(name).map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
        let defined = JS_DefineFunction(cx, global, cname.as_ptr(), Some(func), nargs, 0);
        if defined.is_null() {
            JS_ClearPendingException(raw_cx);
            return Err(CoreError::EngineInit(format!(
                "Failed to register native binding '{}'",
                name
            )));
        }
    }
    Ok(())
}

unsafe extern "C" fn native_get_builtin_source(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let name = get_string_arg(cx, &args, 0);
    if let Some((_, source)) = BUILTIN_SOURCES.iter().find(|&&(key, _)| key == name) {
        set_string_rval(cx, vp, source);
    } else {
        *vp = NullValue();
    }
    true
}

pub(crate) unsafe fn set_string_rval(cx: *mut jsapi::JSContext, vp: *mut JSVal, s: &str) {
    if let Some(cx_non_null) = NonNull::new(cx) {
        let mut cx_wrapped = JSContext::from_ptr(cx_non_null);
        rooted!(in(cx) let mut rval = UndefinedValue());
        s.to_jsval(&mut cx_wrapped, rval.handle_mut());
        *vp = rval.get();
    } else {
        *vp = UndefinedValue();
    }
}

pub(crate) unsafe fn js_val_to_bytes(cx: *mut jsapi::JSContext, val: JSVal) -> Vec<u8> {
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

pub(crate) unsafe fn bytes_to_uint8array(cx: *mut jsapi::JSContext, bytes: &[u8]) -> Option<JSVal> {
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

pub(crate) unsafe fn js_arg_string(cx: *mut jsapi::JSContext, val: JSVal) -> Option<String> {
    if !val.is_string() {
        return None;
    }
    let cx_non_null = NonNull::new(cx)?;
    let nn = NonNull::new(val.to_string())?;
    let cx_wrapped = JSContext::from_ptr(cx_non_null);
    Some(jsstr_to_string(&cx_wrapped, nn))
}

pub(crate) unsafe fn js_arg_opt_u64(val: JSVal) -> Option<u64> {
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

pub(crate) unsafe fn arg_as_string(cx_wrapped: &JSContext, val: JSVal) -> String {
    if val.is_string() {
        if let Some(nn) = NonNull::new(val.to_string()) {
            return jsstr_to_string(cx_wrapped, nn);
        }
    }
    String::new()
}

pub(crate) unsafe fn get_string_arg(
    cx: *mut jsapi::JSContext,
    args: &jsapi::CallArgs,
    idx: u32,
) -> String {
    if args.argc_ > idx {
        let arg = *args.argv_.add(idx as usize);
        if arg.is_string() {
            if let (Some(non_null), Some(cx_non_null)) =
                (NonNull::new(arg.to_string()), NonNull::new(cx))
            {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                return jsstr_to_string(&cx_wrapped, non_null);
            }
        }
    }
    String::new()
}

pub(crate) unsafe fn get_u64_arg(args: &jsapi::CallArgs, idx: u32) -> u64 {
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
