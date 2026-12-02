//! N-API primitive, string, error, type-check, and coercion APIs.

use std::ffi::{c_char, CStr, CString};
use std::ptr::{self, NonNull};

use mozjs::conversions::{jsstr_to_string, ToJSValConvertible};
use mozjs::jsapi::{self, JS_ObjectIsFunction};
use mozjs::jsval::{BooleanValue, DoubleValue, Int32Value, NullValue, ObjectValue, UndefinedValue};
use mozjs::rooted;
use mozjs::rust::wrappers2::{CurrentGlobalOrNull, JS_IsExceptionPending, StrictlyEqual};

use super::{
    check_args, make_js_error, napi_bigint, napi_boolean, napi_boolean_expected, napi_env,
    napi_function, napi_generic_failure, napi_invalid_arg, napi_null, napi_number,
    napi_number_expected, napi_object, napi_pending_exception, napi_status, napi_string,
    napi_string_expected, napi_symbol, napi_undefined, napi_value, napi_valuetype, unwrap_val,
    NAPI_AUTO_LENGTH,
};

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_undefined(env: napi_env, result: *mut napi_value) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).alloc_value(UndefinedValue());
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_null(env: napi_env, result: *mut napi_value) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).alloc_value(NullValue());
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_boolean(
    env: napi_env,
    value: bool,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).alloc_value(BooleanValue(value));
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_global(env: napi_env, result: *mut napi_value) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let cx = env_ref.js_cx();
    let global = CurrentGlobalOrNull(&cx);
    if global.is_null() {
        return env_ref.set_error(napi_generic_failure, "No global object");
    }
    *result = env_ref.alloc_value(ObjectValue(global));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_int32(
    env: napi_env,
    value: i32,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).alloc_value(Int32Value(value));
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_uint32(
    env: napi_env,
    value: u32,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let jsval = if value <= i32::MAX as u32 {
        Int32Value(value as i32)
    } else {
        DoubleValue(value as f64)
    };
    *result = (*env).alloc_value(jsval);
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_int64(
    env: napi_env,
    value: i64,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).alloc_value(DoubleValue(value as f64));
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_double(
    env: napi_env,
    value: f64,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).alloc_value(DoubleValue(value));
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_string_utf8(
    env: napi_env,
    str_ptr: *const c_char,
    length: usize,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null(), str_ptr.is_null() && length != 0);
    let env_ref = &*env;
    let s = if str_ptr.is_null() {
        String::new()
    } else if length == NAPI_AUTO_LENGTH {
        CStr::from_ptr(str_ptr).to_string_lossy().into_owned()
    } else {
        let bytes = std::slice::from_raw_parts(str_ptr as *const u8, length);
        String::from_utf8_lossy(bytes).into_owned()
    };
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let mut rval = UndefinedValue());
    s.to_jsval(&mut cx, rval.handle_mut());
    *result = env_ref.alloc_value(rval.get());
    env_ref.clear_error()
}

unsafe fn create_js_error_with_ctor(
    env: napi_env,
    ctor_name: &[u8],
    code: napi_value,
    msg: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let cx = env_ref.js_cx();
    let msg_val = unwrap_val(msg).unwrap_or_else(UndefinedValue);
    let msg_str = if msg_val.is_string() {
        jsstr_to_string(&cx, NonNull::new_unchecked(msg_val.to_string()))
    } else {
        String::new()
    };
    let msg_cstr = CString::new(msg_str).unwrap_or_default();
    let code_cstr = if let Some(cv) = unwrap_val(code) {
        if cv.is_string() {
            Some(
                CString::new(jsstr_to_string(&cx, NonNull::new_unchecked(cv.to_string())))
                    .unwrap_or_default(),
            )
        } else {
            None
        }
    } else {
        None
    };
    let err_val = make_js_error(
        env_ref,
        ctor_name,
        msg_cstr.as_ptr(),
        code_cstr
            .as_ref()
            .map(|c| c.as_ptr())
            .unwrap_or(ptr::null()),
    );
    *result = env_ref.alloc_value(err_val);
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_error(
    env: napi_env,
    code: napi_value,
    msg: napi_value,
    result: *mut napi_value,
) -> napi_status {
    create_js_error_with_ctor(env, b"Error\0", code, msg, result)
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_type_error(
    env: napi_env,
    code: napi_value,
    msg: napi_value,
    result: *mut napi_value,
) -> napi_status {
    create_js_error_with_ctor(env, b"TypeError\0", code, msg, result)
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_typeof(
    env: napi_env,
    value: napi_value,
    result: *mut napi_valuetype,
) -> napi_status {
    check_args!(env, result.is_null());
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return (*env).set_error(napi_invalid_arg, "Null napi_value"),
    };
    *result = if val.is_undefined() {
        napi_undefined
    } else if val.is_null() {
        napi_null
    } else if val.is_boolean() {
        napi_boolean
    } else if val.is_number() {
        napi_number
    } else if val.is_string() {
        napi_string
    } else if val.is_symbol() {
        napi_symbol
    } else if val.is_bigint() {
        napi_bigint
    } else if val.is_object() {
        if JS_ObjectIsFunction(val.to_object()) {
            napi_function
        } else {
            napi_object
        }
    } else {
        napi_undefined
    };
    (*env).clear_error()
}

fn ecma_to_uint32(n: f64) -> u32 {
    if !n.is_finite() || n == 0.0 {
        return 0;
    }
    let two32 = 4_294_967_296.0_f64;
    let mut rem = n.trunc() % two32;
    if rem < 0.0 {
        rem += two32;
    }
    if rem >= two32 {
        rem = 0.0;
    }
    rem as u32
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_value_int32(
    env: napi_env,
    value: napi_value,
    result: *mut i32,
) -> napi_status {
    check_args!(env, result.is_null());
    let val = match unwrap_val(value) {
        Some(v) if v.is_number() => v,
        _ => return (*env).set_error(napi_number_expected, "Expected number"),
    };
    *result = if val.is_int32() {
        val.to_int32()
    } else {
        ecma_to_uint32(val.to_number()) as i32
    };
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_value_uint32(
    env: napi_env,
    value: napi_value,
    result: *mut u32,
) -> napi_status {
    check_args!(env, result.is_null());
    let val = match unwrap_val(value) {
        Some(v) if v.is_number() => v,
        _ => return (*env).set_error(napi_number_expected, "Expected number"),
    };
    *result = if val.is_int32() {
        val.to_int32() as u32
    } else {
        ecma_to_uint32(val.to_number())
    };
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_value_int64(
    env: napi_env,
    value: napi_value,
    result: *mut i64,
) -> napi_status {
    check_args!(env, result.is_null());
    let val = match unwrap_val(value) {
        Some(v) if v.is_number() => v,
        _ => return (*env).set_error(napi_number_expected, "Expected number"),
    };
    *result = if val.is_int32() {
        val.to_int32() as i64
    } else {
        val.to_number() as i64
    };
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_value_double(
    env: napi_env,
    value: napi_value,
    result: *mut f64,
) -> napi_status {
    check_args!(env, result.is_null());
    let val = match unwrap_val(value) {
        Some(v) if v.is_number() => v,
        _ => return (*env).set_error(napi_number_expected, "Expected number"),
    };
    *result = val.to_number();
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_value_bool(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let val = match unwrap_val(value) {
        Some(v) if v.is_boolean() => v,
        _ => return (*env).set_error(napi_boolean_expected, "Expected boolean"),
    };
    *result = val.to_boolean();
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_value_string_utf8(
    env: napi_env,
    value: napi_value,
    buf: *mut c_char,
    bufsize: usize,
    result: *mut usize,
) -> napi_status {
    check_args!(env, buf.is_null() && result.is_null());
    let val = match unwrap_val(value) {
        Some(v) if v.is_string() => v,
        _ => return (*env).set_error(napi_string_expected, "Expected string"),
    };
    let cx = (*env).js_cx();
    let s = jsstr_to_string(&cx, NonNull::new_unchecked(val.to_string()));
    let bytes = s.as_bytes();
    if buf.is_null() {
        *result = bytes.len();
    } else if bufsize > 0 {
        let mut to_copy = bytes.len().min(bufsize - 1);
        while to_copy > 0 && !s.is_char_boundary(to_copy) {
            to_copy -= 1;
        }
        ptr::copy_nonoverlapping(bytes.as_ptr(), buf as *mut u8, to_copy);
        *(buf as *mut u8).add(to_copy) = 0;
        if !result.is_null() {
            *result = to_copy;
        }
    } else if !result.is_null() {
        *result = 0;
    }
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_coerce_to_bool(
    env: napi_env,
    value: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null napi_value"),
    };
    let raw_cx = env_ref.cx;
    rooted!(in(raw_cx) let val_root = val);
    let b = jsapi::ToBooleanSlow(val_root.handle().into());
    *result = env_ref.alloc_value(BooleanValue(b));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_coerce_to_number(
    env: napi_env,
    value: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null napi_value"),
    };
    let raw_cx = env_ref.cx;
    let cx = env_ref.js_cx();
    rooted!(in(raw_cx) let val_root = val);
    let mut num = 0.0f64;
    if !jsapi::ToNumberSlow(raw_cx, val_root.handle().into(), &mut num) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to coerce to number");
    }
    *result = env_ref.alloc_value(DoubleValue(num));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_coerce_to_object(
    env: napi_env,
    value: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null napi_value"),
    };
    let raw_cx = env_ref.cx;
    let cx = env_ref.js_cx();
    rooted!(in(raw_cx) let val_root = val);
    let obj = jsapi::ToObjectSlow(raw_cx, val_root.handle().into(), false);
    if obj.is_null() {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to coerce to object");
    }
    *result = env_ref.alloc_value(ObjectValue(obj));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_coerce_to_string(
    env: napi_env,
    value: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null napi_value"),
    };
    let raw_cx = env_ref.cx;
    let cx = env_ref.js_cx();
    rooted!(in(raw_cx) let val_root = val);
    let s = jsapi::ToStringSlow(raw_cx, val_root.handle().into());
    if s.is_null() {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to coerce to string");
    }
    *result = env_ref.alloc_value(mozjs::jsval::StringValue(&*s));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_strict_equals(
    env: napi_env,
    lhs: napi_value,
    rhs: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let lval = match unwrap_val(lhs) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null lhs"),
    };
    let rval = match unwrap_val(rhs) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null rhs"),
    };
    let raw_cx = env_ref.cx;
    let cx = env_ref.js_cx();
    rooted!(in(raw_cx) let lhs_root = lval);
    rooted!(in(raw_cx) let rhs_root = rval);
    let mut eq = false;
    if !StrictlyEqual(&cx, lhs_root.handle(), rhs_root.handle(), &mut eq) {
        return env_ref.set_error(napi_generic_failure, "Strict equals failed");
    }
    *result = eq;
    env_ref.clear_error()
}
