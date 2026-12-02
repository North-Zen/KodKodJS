//! N-API Buffer, ArrayBuffer, and TypedArray APIs.

use std::ffi::c_void;
use std::ptr;

use mozjs::jsapi;
use mozjs::jsval::{JSVal, ObjectValue, UndefinedValue};
use mozjs::rooted;
use mozjs::rust::wrappers2::{Call, CurrentGlobalOrNull, JS_GetProperty};

use super::{
    check_args, napi_bigint64_array, napi_biguint64_array, napi_env, napi_float32_array,
    napi_float64_array, napi_generic_failure, napi_int16_array, napi_int32_array, napi_int8_array,
    napi_invalid_arg, napi_object_expected, napi_status, napi_typedarray_type, napi_uint16_array,
    napi_uint32_array, napi_uint8_array, napi_uint8_clamped_array, napi_value, unwrap_val,
    NapiEnvImpl,
};

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_is_buffer(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => {
            *result = false;
            return env_ref.clear_error();
        }
    };
    if !val.is_object() {
        *result = false;
        return env_ref.clear_error();
    }
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    let obj = val.to_object();
    rooted!(in(raw_cx) let obj_root = obj);
    rooted!(in(raw_cx) let mut is_buf_prop = UndefinedValue());
    let has_flag = JS_GetProperty(
        &mut cx,
        obj_root.handle(),
        c"_isBuffer".as_ptr(),
        is_buf_prop.handle_mut(),
    ) && is_buf_prop.get().is_boolean()
        && is_buf_prop.get().to_boolean();
    *result = has_flag
        || (jsapi::JS_IsTypedArrayObject(obj)
            && jsapi::JS_GetArrayBufferViewType(obj) == jsapi::JS::Scalar::Type::Uint8);
    env_ref.clear_error()
}

/// # Safety
/// Must be called on the active JS thread while `env_ref.cx` is inside a valid realm.
unsafe fn create_buffer_object(
    env_ref: &NapiEnvImpl,
    length: usize,
) -> Result<*mut jsapi::JSObject, napi_status> {
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    // Create an ArrayBuffer so the backing store is out-of-line (stable pointer) when length > 0,
    // then wrap it in globalThis.Buffer if available (else Uint8Array).
    let ab = jsapi::NewArrayBuffer(raw_cx, length);
    if ab.is_null() {
        return Err(env_ref.set_error(napi_generic_failure, "Failed to allocate ArrayBuffer"));
    }
    rooted!(in(raw_cx) let ab_val = ObjectValue(ab));
    rooted!(in(raw_cx) let global = CurrentGlobalOrNull(&cx));
    rooted!(in(raw_cx) let mut buf_ctor = UndefinedValue());
    if !global.get().is_null()
        && JS_GetProperty(
            &mut cx,
            global.handle(),
            c"Buffer".as_ptr(),
            buf_ctor.handle_mut(),
        )
        && buf_ctor.get().is_object()
    {
        rooted!(in(raw_cx) let ctor_obj = buf_ctor.get().to_object());
        rooted!(in(raw_cx) let mut from_fn = UndefinedValue());
        if JS_GetProperty(
            &mut cx,
            ctor_obj.handle(),
            c"from".as_ptr(),
            from_fn.handle_mut(),
        ) && from_fn.get().is_object()
        {
            let args_arr = [ab_val.get()];
            let args = jsapi::HandleValueArray {
                length_: 1,
                elements_: args_arr.as_ptr() as *mut JSVal,
            };
            rooted!(in(raw_cx) let mut rval = UndefinedValue());
            if Call(
                &mut cx,
                buf_ctor.handle(),
                from_fn.handle(),
                &args,
                rval.handle_mut(),
            ) && rval.get().is_object()
            {
                return Ok(rval.get().to_object());
            }
        }
    }
    rooted!(in(raw_cx) let ab_root = ab);
    let ta = jsapi::JS_NewUint8ArrayWithBuffer(raw_cx, ab_root.handle().into(), 0, length as i64);
    if ta.is_null() {
        return Err(env_ref.set_error(napi_generic_failure, "Failed to create Uint8Array"));
    }
    Ok(ta)
}

/// # Safety
/// `view_obj` must be a non-null ArrayBufferView object owned by `env_ref.cx`.
unsafe fn get_out_of_line_view_data(
    env_ref: &NapiEnvImpl,
    view_obj: *mut jsapi::JSObject,
) -> Result<(usize, *mut c_void), napi_status> {
    if !jsapi::JS::EnsureNonInlineArrayBufferOrView(env_ref.cx, view_obj) {
        return Err(env_ref.set_error(
            napi_generic_failure,
            "Failed to move ArrayBufferView backing storage out-of-line",
        ));
    }
    let mut byte_len = 0usize;
    let mut is_shared = false;
    let mut data_ptr: *mut u8 = ptr::null_mut();
    jsapi::js::GetArrayBufferViewLengthAndData(
        view_obj,
        &mut byte_len,
        &mut is_shared,
        &mut data_ptr,
    );
    Ok((byte_len, data_ptr as *mut c_void))
}

/// # Safety
/// `ab_obj` must be a non-null ArrayBuffer object owned by `env_ref.cx`.
unsafe fn get_out_of_line_arraybuffer_data(
    env_ref: &NapiEnvImpl,
    ab_obj: *mut jsapi::JSObject,
) -> Result<(usize, *mut c_void), napi_status> {
    if !jsapi::JS::EnsureNonInlineArrayBufferOrView(env_ref.cx, ab_obj) {
        return Err(env_ref.set_error(
            napi_generic_failure,
            "Failed to move ArrayBuffer backing storage out-of-line",
        ));
    }
    let mut byte_len = 0usize;
    let mut is_shared = false;
    let mut data_ptr: *mut u8 = ptr::null_mut();
    jsapi::JS::GetArrayBufferLengthAndData(ab_obj, &mut byte_len, &mut is_shared, &mut data_ptr);
    Ok((byte_len, data_ptr as *mut c_void))
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_buffer(
    env: napi_env,
    length: usize,
    data: *mut *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let buf_obj = match create_buffer_object(env_ref, length) {
        Ok(o) => o,
        Err(st) => return st,
    };
    if !data.is_null() {
        match get_out_of_line_view_data(env_ref, buf_obj) {
            Ok((_, ptr)) => *data = ptr,
            Err(st) => return st,
        }
    }
    *result = env_ref.alloc_value(ObjectValue(buf_obj));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_buffer_copy(
    env: napi_env,
    length: usize,
    data: *const c_void,
    result_data: *mut *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null(), length > 0 && data.is_null());
    let env_ref = &*env;
    let buf_obj = match create_buffer_object(env_ref, length) {
        Ok(o) => o,
        Err(st) => return st,
    };
    let (_, dst) = match get_out_of_line_view_data(env_ref, buf_obj) {
        Ok(pair) => pair,
        Err(st) => return st,
    };
    if length > 0 && !dst.is_null() {
        ptr::copy_nonoverlapping(data as *const u8, dst as *mut u8, length);
    }
    if !result_data.is_null() {
        *result_data = dst;
    }
    *result = env_ref.alloc_value(ObjectValue(buf_obj));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_buffer_info(
    env: napi_env,
    value: napi_value,
    data: *mut *mut c_void,
    length: *mut usize,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let obj = match unwrap_val(value) {
        Some(v) if v.is_object() && jsapi::JS_IsArrayBufferViewObject(v.to_object()) => {
            v.to_object()
        }
        _ => return env_ref.set_error(napi_object_expected, "Expected Buffer/TypedArray"),
    };
    if !data.is_null() {
        match get_out_of_line_view_data(env_ref, obj) {
            Ok((byte_len, ptr)) => {
                *data = ptr;
                if !length.is_null() {
                    *length = byte_len;
                }
            }
            Err(st) => return st,
        }
    } else if !length.is_null() {
        *length = jsapi::JS_GetArrayBufferViewByteLength(obj);
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_is_arraybuffer(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let is_ab = match unwrap_val(value) {
        Some(v) if v.is_object() => jsapi::IsArrayBufferObject(v.to_object()),
        _ => false,
    };
    *result = is_ab;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_arraybuffer(
    env: napi_env,
    byte_length: usize,
    data: *mut *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let ab = jsapi::NewArrayBuffer(env_ref.cx, byte_length);
    if ab.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create ArrayBuffer");
    }
    if !data.is_null() {
        match get_out_of_line_arraybuffer_data(env_ref, ab) {
            Ok((_, ptr)) => *data = ptr,
            Err(st) => return st,
        }
    }
    *result = env_ref.alloc_value(ObjectValue(ab));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_arraybuffer_info(
    env: napi_env,
    arraybuffer: napi_value,
    data: *mut *mut c_void,
    byte_length: *mut usize,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let ab = match unwrap_val(arraybuffer) {
        Some(v) if v.is_object() && jsapi::IsArrayBufferObject(v.to_object()) => v.to_object(),
        _ => return env_ref.set_error(napi_invalid_arg, "Expected ArrayBuffer"),
    };
    if !data.is_null() {
        match get_out_of_line_arraybuffer_data(env_ref, ab) {
            Ok((len, ptr)) => {
                *data = ptr;
                if !byte_length.is_null() {
                    *byte_length = len;
                }
            }
            Err(st) => return st,
        }
    } else if !byte_length.is_null() {
        *byte_length = jsapi::GetArrayBufferByteLength(ab);
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_is_typedarray(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let is_ta = match unwrap_val(value) {
        Some(v) if v.is_object() => jsapi::JS_IsTypedArrayObject(v.to_object()),
        _ => false,
    };
    *result = is_ta;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_typedarray(
    env: napi_env,
    type_: napi_typedarray_type,
    length: usize,
    arraybuffer: napi_value,
    byte_offset: usize,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let ab = match unwrap_val(arraybuffer) {
        Some(v) if v.is_object() && jsapi::IsArrayBufferObject(v.to_object()) => v.to_object(),
        _ => return env_ref.set_error(napi_invalid_arg, "Expected ArrayBuffer"),
    };
    let raw_cx = env_ref.cx;
    rooted!(in(raw_cx) let ab_root = ab);
    let len_i64 = length as i64;
    let ta = match type_ {
        napi_int8_array => {
            jsapi::JS_NewInt8ArrayWithBuffer(raw_cx, ab_root.handle().into(), byte_offset, len_i64)
        }
        napi_uint8_array => {
            jsapi::JS_NewUint8ArrayWithBuffer(raw_cx, ab_root.handle().into(), byte_offset, len_i64)
        }
        napi_uint8_clamped_array => jsapi::JS_NewUint8ClampedArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        napi_int16_array => {
            jsapi::JS_NewInt16ArrayWithBuffer(raw_cx, ab_root.handle().into(), byte_offset, len_i64)
        }
        napi_uint16_array => jsapi::JS_NewUint16ArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        napi_int32_array => {
            jsapi::JS_NewInt32ArrayWithBuffer(raw_cx, ab_root.handle().into(), byte_offset, len_i64)
        }
        napi_uint32_array => jsapi::JS_NewUint32ArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        napi_float32_array => jsapi::JS_NewFloat32ArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        napi_float64_array => jsapi::JS_NewFloat64ArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        napi_bigint64_array => jsapi::JS_NewBigInt64ArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        napi_biguint64_array => jsapi::JS_NewBigUint64ArrayWithBuffer(
            raw_cx,
            ab_root.handle().into(),
            byte_offset,
            len_i64,
        ),
        _ => return env_ref.set_error(napi_invalid_arg, "Invalid typedarray type"),
    };
    if ta.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create TypedArray");
    }
    *result = env_ref.alloc_value(ObjectValue(ta));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_typedarray_info(
    env: napi_env,
    typedarray: napi_value,
    type_: *mut napi_typedarray_type,
    length: *mut usize,
    data: *mut *mut c_void,
    arraybuffer: *mut napi_value,
    byte_offset: *mut usize,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let ta = match unwrap_val(typedarray) {
        Some(v) if v.is_object() && jsapi::JS_IsTypedArrayObject(v.to_object()) => v.to_object(),
        _ => return env_ref.set_error(napi_invalid_arg, "Expected TypedArray"),
    };
    if !type_.is_null() {
        let sm_type = jsapi::JS_GetArrayBufferViewType(ta);
        *type_ = match sm_type {
            jsapi::JS::Scalar::Type::Int8 => napi_int8_array,
            jsapi::JS::Scalar::Type::Uint8 => napi_uint8_array,
            jsapi::JS::Scalar::Type::Uint8Clamped => napi_uint8_clamped_array,
            jsapi::JS::Scalar::Type::Int16 => napi_int16_array,
            jsapi::JS::Scalar::Type::Uint16 => napi_uint16_array,
            jsapi::JS::Scalar::Type::Int32 => napi_int32_array,
            jsapi::JS::Scalar::Type::Uint32 => napi_uint32_array,
            jsapi::JS::Scalar::Type::Float32 => napi_float32_array,
            jsapi::JS::Scalar::Type::Float64 => napi_float64_array,
            jsapi::JS::Scalar::Type::BigInt64 => napi_bigint64_array,
            jsapi::JS::Scalar::Type::BigUint64 => napi_biguint64_array,
            _ => napi_uint8_array,
        };
    }
    if !length.is_null() {
        *length = jsapi::JS_GetTypedArrayLength(ta);
    }
    if !byte_offset.is_null() {
        *byte_offset = jsapi::JS_GetArrayBufferViewByteOffset(ta);
    }
    if !data.is_null() {
        match get_out_of_line_view_data(env_ref, ta) {
            Ok((_, ptr)) => *data = ptr,
            Err(st) => return st,
        }
    }
    if !arraybuffer.is_null() {
        let raw_cx = env_ref.cx;
        rooted!(in(raw_cx) let ta_root = ta);
        let mut is_shared = false;
        let ab =
            jsapi::JS_GetArrayBufferViewBuffer(raw_cx, ta_root.handle().into(), &mut is_shared);
        if ab.is_null() {
            return env_ref.set_error(napi_generic_failure, "Failed to get ArrayBuffer");
        }
        *arraybuffer = env_ref.alloc_value(ObjectValue(ab));
    }
    env_ref.clear_error()
}
