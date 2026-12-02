//! Native N-API, child_process, test runner, TypeScript, worker, and SQLite bindings.

use std::cell::RefCell;
use std::ffi::CString;
use std::ptr::NonNull;

use mozjs::context::JSContext;
use mozjs::conversions::jsstr_to_string;
use mozjs::jsapi::{self, JS_CallArgsFromVp};
use mozjs::jsval::{BooleanValue, DoubleValue, Int32Value, JSVal, NullValue, UndefinedValue};

#[cfg(feature = "sqlite")]
use crate::sqlite;
use crate::{child_process, napi, ts, worker};

use super::{get_string_arg, get_u64_arg, set_string_rval, NativeBinding};

thread_local! {
    static LAST_TEST_COUNTS: RefCell<Option<(usize, usize, usize)>> = const { RefCell::new(None) };
}

pub fn take_last_test_counts() -> Option<(usize, usize, usize)> {
    LAST_TEST_COUNTS.with(|c| c.borrow_mut().take())
}

pub(super) fn native_bindings() -> Vec<NativeBinding> {
    vec![
        ("__kod_dlopen", native_dlopen, 2),
        ("__kod_napi_poll_async_work", native_napi_poll_async_work, 0),
        ("__kod_napi_has_async_work", native_napi_has_async_work, 0),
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
        #[cfg(feature = "sqlite")]
        ("__kod_sqlite_open", native_sqlite_open, 1),
        #[cfg(feature = "sqlite")]
        ("__kod_sqlite_close", native_sqlite_close, 1),
        #[cfg(feature = "sqlite")]
        ("__kod_sqlite_exec", native_sqlite_exec, 2),
        #[cfg(feature = "sqlite")]
        ("__kod_sqlite_run", native_sqlite_run, 3),
        #[cfg(feature = "sqlite")]
        ("__kod_sqlite_get", native_sqlite_get, 3),
        #[cfg(feature = "sqlite")]
        ("__kod_sqlite_all", native_sqlite_all, 3),
    ]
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
        Ok(id) => *vp = DoubleValue(id as f64),
        Err(_) => *vp = Int32Value(-1),
    }
    true
}

unsafe extern "C" fn native_worker_post_to_worker(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    let msg = get_string_arg(cx, &args, 1);
    *vp = BooleanValue(worker::post_to_worker(id, &msg));
    true
}

unsafe extern "C" fn native_worker_post_to_parent(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let msg = get_string_arg(cx, &args, 0);
    *vp = BooleanValue(worker::post_to_parent(&msg));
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
    *vp = BooleanValue(worker::terminate_worker(id));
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

#[cfg(feature = "sqlite")]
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

#[cfg(feature = "sqlite")]
unsafe extern "C" fn native_sqlite_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    *vp = BooleanValue(sqlite::db_close(id));
    true
}

#[cfg(feature = "sqlite")]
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

#[cfg(feature = "sqlite")]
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

#[cfg(feature = "sqlite")]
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

#[cfg(feature = "sqlite")]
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
