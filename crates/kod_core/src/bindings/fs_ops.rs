//! Native filesystem and CJS module resolution bindings (`fs_ops`).

use std::path::Path;
use std::ptr::NonNull;

use mozjs::context::JSContext;
use mozjs::conversions::jsstr_to_string;
use mozjs::jsapi::{self, JS_CallArgsFromVp};
use mozjs::jsval::{BooleanValue, DoubleValue, JSVal, NullValue, UndefinedValue};

use crate::{fs, resolver};

use super::{
    bytes_to_uint8array, js_arg_opt_u64, js_arg_string, js_val_to_bytes, set_string_rval,
    NativeBinding,
};

pub(super) fn native_bindings() -> Vec<NativeBinding> {
    vec![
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
    ]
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
