//! Native process, stdio, console, OS, timing, benchmark, and tuner bindings.

use std::collections::HashMap;
use std::ptr::NonNull;
use std::sync::OnceLock;
use std::time::Instant;

use mozjs::context::JSContext;
use mozjs::conversions::jsstr_to_string;
use mozjs::jsapi::{self, JS_CallArgsFromVp};
#[cfg(feature = "bench")]
use mozjs::jsval::UndefinedValue;
use mozjs::jsval::{BooleanValue, DoubleValue, Int32Value, JSVal, NullValue};

use super::{get_string_arg, set_string_rval, NativeBinding};

static START_TIME: OnceLock<Instant> = OnceLock::new();

fn get_start_time() -> &'static Instant {
    START_TIME.get_or_init(Instant::now)
}

pub(super) fn native_bindings() -> Vec<NativeBinding> {
    vec![
        ("print", native_print, 1),
        ("__kod_stdout_write", native_stdout_write, 1),
        ("__kod_stderr_write", native_stderr_write, 1),
        ("__kod_isatty", native_isatty, 1),
        ("__kod_now", native_now, 0),
        #[cfg(feature = "bench")]
        ("__kod_bench_noop", native_bench_noop, 0),
        #[cfg(feature = "bench")]
        ("__kod_bench_add", native_bench_add, 2),
        #[cfg(feature = "bench")]
        ("__kod_gc", native_gc, 0),
        #[cfg(feature = "bench")]
        ("__kod_heap_stats", native_heap_stats, 0),
        ("__kod_cwd", native_cwd, 0),
        ("__kod_pid", native_pid, 0),
        ("__kod_read_line", native_read_line, 0),
        ("__kod_exit", native_exit, 1),
        ("__kod_exec_path", native_exec_path, 0),
        ("__kod_signal_subscribe", native_signal_subscribe, 1),
        ("__kod_signal_unsubscribe", native_signal_unsubscribe, 1),
        ("__kod_signal_poll", native_signal_poll, 0),
        ("__kod_process_kill", native_process_kill, 2),
        ("__kod_get_env", native_get_env, 0),
        ("__kod_get_argv", native_get_argv, 0),
        ("__kod_platform", native_platform, 0),
        ("__kod_arch", native_arch, 0),
        ("__kod_version", native_version, 0),
        ("__kod_os_cpus", native_os_cpus, 0),
        ("__kod_os_memory", native_os_memory, 0),
        ("__kod_os_homedir", native_os_homedir, 0),
        ("__kod_os_hostname", native_os_hostname, 0),
        ("__kod_tuner_get_metrics", native_tuner_get_metrics, 0),
    ]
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
    args.rval().set(Int32Value(pid));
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
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let code = if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        if arg.is_int32() {
            arg.to_int32()
        } else if arg.is_double() {
            arg.to_double() as i32
        } else {
            0
        }
    } else {
        0
    };
    crate::runtime_state::request_exit(crate::runtime_state::current_runtime_id(), code);
    // Returning `false` without a pending JS exception raises an uncatchable termination
    // that unwinds the JS stack so `Runtime` drops before `std::process::exit(code)`.
    jsapi::JS_ClearPendingException(cx);
    false
}

unsafe extern "C" fn native_exec_path(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    set_string_rval(cx, vp, &exe);
    true
}

unsafe extern "C" fn native_signal_subscribe(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let signal_name = get_string_arg(cx, &args, 0);
    let ok = crate::signals::subscribe(&signal_name);
    args.rval().set(BooleanValue(ok));
    true
}

unsafe extern "C" fn native_signal_unsubscribe(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let signal_name = get_string_arg(cx, &args, 0);
    crate::signals::unsubscribe(&signal_name);
    args.rval().set(BooleanValue(true));
    true
}

unsafe extern "C" fn native_signal_poll(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = crate::signals::poll_signals();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_process_kill(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let pid = if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        if arg.is_int32() {
            arg.to_int32()
        } else if arg.is_double() {
            arg.to_double() as i32
        } else {
            0
        }
    } else {
        0
    };
    let signal_str = if args.argc_ >= 2 {
        get_string_arg(cx, &args, 1)
    } else {
        "SIGTERM".to_string()
    };
    let payload = match crate::signals::kill_process(pid, &signal_str) {
        Ok(()) => serde_json::json!({ "ok": true }).to_string(),
        Err((code, message)) => serde_json::json!({
            "ok": false,
            "code": code,
            "message": message,
        })
        .to_string(),
    };
    set_string_rval(cx, vp, &payload);
    true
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

/// Benchmark-only: force a full GC and return nothing.
#[cfg(feature = "bench")]
unsafe extern "C" fn native_gc(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    jsapi::JS_GC(cx, jsapi::JS::GCReason::API);
    *vp = UndefinedValue();
    true
}

/// Benchmark-only: SpiderMonkey GC heap counters as a JSON string.
#[cfg(feature = "bench")]
unsafe extern "C" fn native_heap_stats(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    use jsapi::JSGCParamKey as K;
    let g = |k: K| jsapi::JS_GetGCParameter(cx, k);
    let json = format!(
        "{{\"gcBytes\":{},\"totalChunks\":{},\"unusedChunks\":{},\"majorGC\":{},\"minorGC\":{},\"nurseryBytes\":{},\"maxNurseryBytes\":{}}}",
        g(K::JSGC_BYTES),
        g(K::JSGC_TOTAL_CHUNKS),
        g(K::JSGC_UNUSED_CHUNKS),
        g(K::JSGC_MAJOR_GC_NUMBER),
        g(K::JSGC_MINOR_GC_NUMBER),
        g(K::JSGC_NURSERY_BYTES),
        g(K::JSGC_MAX_NURSERY_BYTES),
    );
    set_string_rval(cx, vp, &json);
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

unsafe extern "C" fn native_tuner_get_metrics(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let metrics = crate::runtime_state::current_runtime_tuner()
        .supervisor
        .metrics();
    let json = serde_json::to_string(&metrics).unwrap_or_else(|_| "{}".to_string());
    set_string_rval(cx, vp, &json);
    true
}
