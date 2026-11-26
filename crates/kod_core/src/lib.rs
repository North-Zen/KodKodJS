//! KodKodJS Core Runtime
//!
//! Provides SpiderMonkey isolate lifecycle management, JS execution context,
//! and event loop abstractions via `mozjs`.

use mozjs::context::JSContext;
use mozjs::conversions::{jsstr_to_string, ToJSValConvertible};
use mozjs::jsapi::{
    self, JS_CallArgsFromVp, JS_NewGlobalObject, OnNewGlobalHookOption,
};
use mozjs::jsval::{BooleanValue, DoubleValue, Int32Value, JSVal, NullValue, UndefinedValue};
use mozjs::realm::AutoRealm;
use mozjs::rooted;
use mozjs::rust::wrappers2::JS_DefineFunction;
use mozjs::rust::{
    evaluate_script, CompileOptionsWrapper, JSEngine, RealmOptions, Runtime as MozRuntime,
    SIMPLE_GLOBAL_CLASS,
};
use std::collections::HashMap;
use std::ffi::CString;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::OnceLock;
use std::time::Instant;
use thiserror::Error;

use md5::Md5;
use rand::RngCore;
use sha2::{Digest, Sha256, Sha384, Sha512};
use uuid::Uuid;

pub mod http;
pub mod net;
pub mod zlib;
pub mod dns;

const PATH_JS: &str = include_str!("../../../js/path.js");
const EVENTS_JS: &str = include_str!("../../../js/events.js");
const FS_JS: &str = include_str!("../../../js/fs.js");
const BUFFER_JS: &str = include_str!("../../../js/buffer.js");
const UTIL_JS: &str = include_str!("../../../js/util.js");
const OS_JS: &str = include_str!("../../../js/os.js");
const HTTP_JS: &str = include_str!("../../../js/http.js");
const CRYPTO_JS: &str = include_str!("../../../js/crypto.js");
const ZLIB_JS: &str = include_str!("../../../js/zlib.js");
const NET_JS: &str = include_str!("../../../js/net.js");
const STREAM_JS: &str = include_str!("../../../js/stream.js");
const DNS_JS: &str = include_str!("../../../js/dns.js");
const URL_JS: &str = include_str!("../../../js/url.js");
const STRING_DECODER_JS: &str = include_str!("../../../js/string_decoder.js");
const QUERYSTRING_JS: &str = include_str!("../../../js/querystring.js");
const TTY_JS: &str = include_str!("../../../js/tty.js");
const ASSERT_JS: &str = include_str!("../../../js/assert.js");
const DIAGNOSTICS_CHANNEL_JS: &str = include_str!("../../../js/diagnostics_channel.js");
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

        if arg.is_string() {
            let jsstr = arg.to_string();
            if let Some(non_null) = NonNull::new(jsstr) {
                if let Some(cx_non_null) = NonNull::new(cx) {
                    let cx_wrapped = JSContext::from_ptr(cx_non_null);
                    let path = jsstr_to_string(&cx_wrapped, non_null);
                    if is_binary {
                        match std::fs::read(&path) {
                            Ok(bytes) => {
                                let hex = crate::zlib::bytes_to_hex(&bytes);
                                set_string_rval(cx, vp, &hex);
                                return true;
                            }
                            Err(_) => {
                                *vp = NullValue();
                                return true;
                            }
                        }
                    } else {
                        match std::fs::read_to_string(&path) {
                            Ok(content) => {
                                set_string_rval(cx, vp, &content);
                                return true;
                            }
                            Err(_) => {
                                match std::fs::read(&path) {
                                    Ok(bytes) => {
                                        let hex = crate::zlib::bytes_to_hex(&bytes);
                                        set_string_rval(cx, vp, &hex);
                                        return true;
                                    }
                                    Err(_) => {
                                        *vp = NullValue();
                                        return true;
                                    }
                                }
                            }
                        }
                    }
                }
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
        let is_hex = if args.argc_ >= 3 {
            let h_arg = *args.argv_.add(2);
            h_arg.is_boolean() && h_arg.to_boolean()
        } else {
            false
        };

        if path_arg.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let path = jsstr_to_string(&cx_wrapped, NonNull::new(path_arg.to_string()).unwrap());

                if is_hex && data_arg.is_string() {
                    let hex = jsstr_to_string(&cx_wrapped, NonNull::new(data_arg.to_string()).unwrap());
                    if let Some(bytes) = crate::zlib::hex_to_bytes(&hex) {
                        match std::fs::write(&path, &bytes) {
                            Ok(_) => {
                                *vp = BooleanValue(true);
                                return true;
                            }
                            Err(_) => {
                                *vp = BooleanValue(false);
                                return true;
                            }
                        }
                    }
                }

                let data = if data_arg.is_string() {
                    jsstr_to_string(&cx_wrapped, NonNull::new(data_arg.to_string()).unwrap())
                } else if data_arg.is_int32() {
                    format!("{}", data_arg.to_int32())
                } else {
                    String::new()
                };
                match std::fs::write(&path, data) {
                    Ok(_) => {
                        *vp = BooleanValue(true);
                        return true;
                    }
                    Err(_) => {
                        *vp = BooleanValue(false);
                        return true;
                    }
                }
            }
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
                let path = jsstr_to_string(&cx_wrapped, NonNull::new(path_arg.to_string()).unwrap());
                if let Ok(meta) = std::fs::metadata(&path) {
                    let is_file = meta.is_file();
                    let is_dir = meta.is_dir();
                    let size = meta.len();
                    let json = format!(r#"{{"isFile":{},"isDirectory":{},"size":{}}}"#, is_file, is_dir, size);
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
            } else if line.starts_with("MemAvailable:") || line.starts_with("MemFree:") {
                if free == 0 {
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
            jsstr_to_string(&cx_wrapped, NonNull::new((*args.argv_.add(1)).to_string()).unwrap())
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

        let req_id = if req_id_val.is_int32() {
            req_id_val.to_int32() as u64
        } else if req_id_val.is_double() {
            req_id_val.to_double() as u64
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

            let body = if body_val.is_string() {
                jsstr_to_string(&cx_wrapped, NonNull::new(body_val.to_string()).unwrap())
            } else {
                String::new()
            };

            let headers: HashMap<String, String> =
                serde_json::from_str(&headers_json).unwrap_or_default();

            let ok = http::send_response(req_id, status, headers, body);
            *vp = BooleanValue(ok);
            return true;
        }
    }
    *vp = BooleanValue(false);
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

            let body = if body_val.is_string() {
                Some(jsstr_to_string(
                    &cx_wrapped,
                    NonNull::new(body_val.to_string()).unwrap(),
                ))
            } else {
                None
            };

            let headers: HashMap<String, String> =
                serde_json::from_str(&headers_json).unwrap_or_default();

            http::send_client_request(id, method, url_str, headers, body);
            *vp = BooleanValue(true);
            return true;
        }
    }
    *vp = BooleanValue(false);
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

unsafe extern "C" fn native_zlib_gunzip(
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
                    if let Ok(decompressed) = zlib::gzip_decompress(&bytes) {
                        let hex_out = zlib::bytes_to_hex(&decompressed);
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
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        if arg.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let hex_in = jsstr_to_string(&cx_wrapped, NonNull::new(arg.to_string()).unwrap());
                if let Some(bytes) = zlib::hex_to_bytes(&hex_in) {
                    if let Ok(decompressed) = zlib::deflate_decompress(&bytes) {
                        let hex_out = zlib::bytes_to_hex(&decompressed);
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

                let native_funcs: [(&str, unsafe extern "C" fn(*mut jsapi::JSContext, std::os::raw::c_uint, *mut JSVal) -> bool, u32); 41] = [
                    ("print", native_print, 1),
                    ("__kod_now", native_now, 0),
                    ("__kod_bench_noop", native_bench_noop, 0),
                    ("__kod_bench_add", native_bench_add, 2),
                    ("__kod_read_file_sync", native_read_file_sync, 1),
                    ("__kod_write_file_sync", native_write_file_sync, 2),
                    ("__kod_file_exists", native_file_exists, 1),
                    ("__kod_stat_sync", native_stat_sync, 1),
                    ("__kod_cwd", native_cwd, 0),
                    ("__kod_pid", native_pid, 0),
                    ("__kod_read_line", native_read_line, 0),
                    ("__kod_exit", native_exit, 1),
                    ("__kod_get_env", native_get_env, 0),
                    ("__kod_get_argv", native_get_argv, 0),
                    ("__kod_platform", native_platform, 0),
                    ("__kod_arch", native_arch, 0),
                    ("__kod_os_cpus", native_os_cpus, 0),
                    ("__kod_os_memory", native_os_memory, 0),
                    ("__kod_os_homedir", native_os_homedir, 0),
                    ("__kod_os_hostname", native_os_hostname, 0),
                    ("__kod_http_listen", native_http_listen, 2),
                    ("__kod_http_poll_requests", native_http_poll_requests, 0),
                    ("__kod_http_respond", native_http_respond, 4),
                    ("__kod_http_close", native_http_close, 1),
                    ("__kod_http_client_request", native_http_client_request, 5),
                    ("__kod_http_poll_client_responses", native_http_poll_client_responses, 0),
                    ("__kod_crypto_hash", native_crypto_hash, 2),
                    ("__kod_crypto_random_bytes", native_crypto_random_bytes, 1),
                    ("__kod_crypto_random_uuid", native_crypto_random_uuid, 0),
                    ("__kod_tuner_get_metrics", native_tuner_get_metrics, 0),
                    ("__kod_zlib_gzip", native_zlib_gzip, 1),
                    ("__kod_zlib_gunzip", native_zlib_gunzip, 1),
                    ("__kod_zlib_deflate", native_zlib_deflate, 1),
                    ("__kod_zlib_inflate", native_zlib_inflate, 1),
                    ("__kod_net_server_listen", native_net_server_listen, 2),
                    ("__kod_net_server_close", native_net_server_close, 1),
                    ("__kod_net_connect", native_net_connect, 2),
                    ("__kod_net_write", native_net_write, 2),
                    ("__kod_net_close", native_net_close, 1),
                    ("__kod_net_poll_events", native_net_poll_events, 0),
                    ("__kod_dns_lookup", native_dns_lookup, 2),
                ];

                for (name, func, nargs) in native_funcs {
                    let cname = CString::new(name).map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
                    JS_DefineFunction(
                        realm_cx,
                        global.handle(),
                        cname.as_ptr(),
                        Some(func),
                        nargs,
                        0,
                    );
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
                    error: (...args) => print('[ERROR]', ...args.map(formatArg)),
                    warn: (...args) => print('[WARN]', ...args.map(formatArg)),
                    info: (...args) => print(...args.map(formatArg))
                }};
                globalThis.performance = {{ now: () => __kod_now() }};

                class KodPromise {{
                    constructor(executor) {{
                        this._state = 'pending';
                        this._value = undefined;
                        this._handlers = [];

                        const resolve = (val) => {{
                            if (this._state !== 'pending') return;
                            if (val && typeof val.then === 'function') {{
                                return val.then(resolve, reject);
                            }}
                            this._state = 'fulfilled';
                            this._value = val;
                            this._executeHandlers();
                        }};

                        const reject = (reason) => {{
                            if (this._state !== 'pending') return;
                            this._state = 'rejected';
                            this._value = reason;
                            this._executeHandlers();
                        }};

                        try {{
                            executor(resolve, reject);
                        }} catch (err) {{
                            reject(err);
                        }}
                    }}

                    _executeHandlers() {{
                        if (this._state === 'pending') return;
                        setTimeout(() => {{
                            for (const {{ onFulfilled, onRejected, resolve, reject }} of this._handlers) {{
                                try {{
                                    if (this._state === 'fulfilled') {{
                                        if (typeof onFulfilled === 'function') {{
                                            resolve(onFulfilled(this._value));
                                        }} else {{
                                            resolve(this._value);
                                        }}
                                    }} else {{
                                        if (typeof onRejected === 'function') {{
                                            resolve(onRejected(this._value));
                                        }} else {{
                                            reject(this._value);
                                        }}
                                    }}
                                }} catch (err) {{
                                    reject(err);
                                }}
                            }}
                            this._handlers = [];
                        }}, 0);
                    }}

                    then(onFulfilled, onRejected) {{
                        return new KodPromise((resolve, reject) => {{
                            this._handlers.push({{ onFulfilled, onRejected, resolve, reject }});
                            this._executeHandlers();
                        }});
                    }}

                    catch(onRejected) {{
                        return this.then(null, onRejected);
                    }}

                    finally(callback) {{
                        return this.then(
                            value => KodPromise.resolve(callback()).then(() => value),
                            reason => KodPromise.resolve(callback()).then(() => {{ throw reason; }})
                        );
                    }}

                    static resolve(val) {{
                        return new KodPromise(resolve => resolve(val));
                    }}

                    static reject(err) {{
                        return new KodPromise((_, reject) => reject(err));
                    }}

                    static all(iterable) {{
                        return new KodPromise((resolve, reject) => {{
                            const items = Array.from(iterable);
                            if (items.length === 0) return resolve([]);
                            const results = new Array(items.length);
                            let completed = 0;
                            items.forEach((item, index) => {{
                                KodPromise.resolve(item).then(res => {{
                                    results[index] = res;
                                    completed++;
                                    if (completed === items.length) resolve(results);
                                }}, reject);
                            }});
                        }});
                    }}

                    static race(iterable) {{
                        return new KodPromise((resolve, reject) => {{
                            for (const item of iterable) {{
                                KodPromise.resolve(item).then(resolve, reject);
                            }}
                        }});
                    }}
                }}

                globalThis.Promise = KodPromise;

                let __timer_counter = 0;
                const __active_timers = new Map();
                globalThis.__kod_active_http_servers = new Map();

                globalThis.__kod_register_http_server = (id, server) => {{
                    globalThis.__kod_active_http_servers.set(id, server);
                }};

                globalThis.__kod_unregister_http_server = (id) => {{
                    globalThis.__kod_active_http_servers.delete(id);
                }};

                globalThis.setTimeout = (callback, delay = 0, ...args) => {{
                    const id = ++__timer_counter;
                    const targetTime = __kod_now() + Math.max(0, Number(delay) || 0);
                    __active_timers.set(id, {{ callback: () => callback(...args), targetTime }});
                    return id;
                }};

                globalThis.clearTimeout = (id) => {{
                    __active_timers.delete(id);
                }};

                globalThis.setImmediate = (callback, ...args) => {{
                    const id = ++__timer_counter;
                    __active_timers.set(id, {{ callback: () => callback(...args), targetTime: 0 }});
                    return id;
                }};

                globalThis.clearImmediate = (id) => {{
                    __active_timers.delete(id);
                }};

                globalThis.setInterval = (callback, delay = 0, ...args) => {{
                    const id = ++__timer_counter;
                    const interval = Math.max(1, Number(delay) || 0);
                    const runner = () => {{
                        try {{
                            callback(...args);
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
                            console.error(err);
                        }}
                    }}

                    if (typeof __kod_http_poll_requests === 'function' && globalThis.__kod_active_http_servers.size > 0) {{
                        const raw = __kod_http_poll_requests();
                        if (raw && raw !== '[]') {{
                            try {{
                                const requests = JSON.parse(raw);
                                for (const item of requests) {{
                                    const server = globalThis.__kod_active_http_servers.get(item.server_id);
                                    if (server) {{
                                        server._handleRequest(item);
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

                    const hasTimers = __active_timers.size > 0;
                    const hasServers = globalThis.__kod_active_http_servers.size > 0;
                    const hasClients = globalThis.__pending_client_requests && globalThis.__pending_client_requests.size > 0;
                    const hasNetServers = globalThis.__active_net_servers && globalThis.__active_net_servers.size > 0;
                    const hasNetSockets = globalThis.__active_net_sockets && globalThis.__active_net_sockets.size > 0;
                    const hasWork = hasServers || hasClients || hasNetServers || hasNetSockets;

                    if (!hasTimers && !hasWork) return -1;
                    if (!hasTimers && hasWork) return 5;

                    let minDelay = Infinity;
                    for (const timer of __active_timers.values()) {{
                        const d = timer.targetTime - now;
                        if (d < minDelay) minDelay = d;
                    }}
                    return Math.max(0, Math.min(minDelay, hasWork ? 5 : minDelay));
                }};

                globalThis.__kod_builtin_path = {:?};
                globalThis.__kod_builtin_events = {:?};
                globalThis.__kod_builtin_fs = {:?};
                globalThis.__kod_builtin_buffer = {:?};
                globalThis.__kod_builtin_util = {:?};
                globalThis.__kod_builtin_os = {:?};
                globalThis.__kod_builtin_http = {:?};
                globalThis.__kod_builtin_crypto = {:?};
                globalThis.__kod_builtin_zlib = {:?};
                globalThis.__kod_builtin_net = {:?};
                globalThis.__kod_builtin_stream = {:?};
                globalThis.__kod_builtin_dns = {:?};
                globalThis.__kod_builtin_url = {:?};
                globalThis.__kod_builtin_string_decoder = {:?};
                globalThis.__kod_builtin_querystring = {:?};
                globalThis.__kod_builtin_tty = {:?};
                globalThis.__kod_builtin_assert = {:?};
                globalThis.__kod_builtin_diagnostics_channel = {:?};
                {}
                "#,
                PATH_JS, EVENTS_JS, FS_JS, BUFFER_JS, UTIL_JS, OS_JS, HTTP_JS, CRYPTO_JS, ZLIB_JS, NET_JS, STREAM_JS, DNS_JS, URL_JS, STRING_DECODER_JS, QUERYSTRING_JS, TTY_JS, ASSERT_JS, DIAGNOSTICS_CHANNEL_JS, LOADER_JS
            );
            let prelude_opts = CompileOptionsWrapper::new(cx, CString::new("<prelude>").map_err(|e| CoreError::ExecutionFailed(e.to_string()))?, 1);
            let _ = evaluate_script(cx, global.handle(), &prelude, rval.handle_mut(), prelude_opts);

            let c_filename = CString::new(filename)
                .map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
            let options = CompileOptionsWrapper::new(cx, c_filename, 1);

            let abs_path = std::fs::canonicalize(filename)
                .unwrap_or_else(|_| Path::new(filename).to_path_buf());
            let filename_str = abs_path.display().to_string();
            let dirname_str = abs_path
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| ".".to_string());

            let wrapped_source = format!(
                r#"(function() {{
  const __filename = {:?};
  const __dirname = {:?};
  const module = {{ exports: {{}}, id: __filename, filename: __filename, loaded: false }};
  const exports = module.exports;
  const localRequire = globalThis.createRequire ? globalThis.createRequire(__dirname) : globalThis.require;
  (function(exports, require, module, __filename, __dirname) {{
{}
  }})(exports, localRequire, module, __filename, __dirname);
  return module.exports;
}})( )"#,
                filename_str, dirname_str, source
            );

            let res = evaluate_script(
                cx,
                global.handle(),
                &wrapped_source,
                rval.handle_mut(),
                options,
            );

            // Drive Event Loop while there are active pending timers
            loop {
                rooted!(in(raw_cx) let mut step_rval = UndefinedValue());
                let loop_name = CString::new("<loop>").map_err(|e| CoreError::ExecutionFailed(e.to_string()))?;
                let loop_opts = CompileOptionsWrapper::new(cx, loop_name, 1);
                let tick_start = Instant::now();
                let _ = evaluate_script(cx, global.handle(), "__kod_step_event_loop();", step_rval.handle_mut(), loop_opts);
                let tick_lag = tick_start.elapsed();
                http::SUPERVISOR.record_tick(tick_lag);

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
