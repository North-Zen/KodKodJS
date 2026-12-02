//! N-API function creation, callback trampoline, invocation, and constructor calls.

use std::ffi::{c_char, c_uint, c_void, CStr, CString};
use std::ptr::{self, NonNull};

use mozjs::context::JSContext;
use mozjs::jsapi::{self, JS_CallArgsFromVp, JS_GetFunctionObject, JS_ObjectIsFunction};
use mozjs::jsval::{DoubleValue, JSVal, ObjectValue, UndefinedValue};
use mozjs::rooted;
use mozjs::rust::wrappers2::{Call, Construct, JS_IsExceptionPending, NewFunctionWithReserved};

use super::{
    check_args, get_or_create_env, napi_callback, napi_callback_info, napi_env,
    napi_function_expected, napi_generic_failure, napi_pending_exception, napi_status, napi_value,
    unwrap_val, NapiCallbackEntry, NapiCallbackInfoImpl, NAPI_AUTO_LENGTH,
};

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
pub(super) unsafe extern "C" fn napi_js_trampoline(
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
