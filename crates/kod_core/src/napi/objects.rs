//! N-API object, array, property, class, and native wrap APIs.

use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr, CString};
use std::ptr;
use std::rc::Rc;

use mozjs::conversions::ToJSValConvertible;
use mozjs::jsapi;
use mozjs::jsval::{DoubleValue, ObjectValue, UndefinedValue};
use mozjs::rooted;
use mozjs::rust::wrappers2::{
    GetArrayLength, GetPropertyKeys, IsArray, JS_DeletePropertyById, JS_GetElement, JS_GetProperty,
    JS_GetPropertyById, JS_HasInstance, JS_HasProperty, JS_HasPropertyById, JS_IdToValue,
    JS_IsExceptionPending, JS_NewPlainObject, JS_SetElement, JS_SetProperty, JS_SetPropertyById,
    JS_ValueToId, NewArrayObject1, NewFunctionWithReserved,
};
use mozjs::rust::IdVector;

use super::functions::{napi_create_function, napi_js_trampoline};
use super::refs_scopes::napi_create_reference;
use super::{
    check_args, napi_array_expected, napi_callback, napi_configurable, napi_enumerable, napi_env,
    napi_finalize, napi_function_expected, napi_generic_failure, napi_invalid_arg,
    napi_name_expected, napi_object_expected, napi_ok, napi_pending_exception,
    napi_property_descriptor, napi_ref, napi_static, napi_status, napi_value, napi_writable,
    unwrap_val, NapiCallbackEntry, NapiWrapRecord, NAPI_AUTO_LENGTH,
};

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_object(env: napi_env, result: *mut napi_value) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let mut cx = env_ref.js_cx();
    let obj = JS_NewPlainObject(&mut cx);
    if obj.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create object");
    }
    *result = env_ref.alloc_value(ObjectValue(obj));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_array(env: napi_env, result: *mut napi_value) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let mut cx = env_ref.js_cx();
    let arr = NewArrayObject1(&mut cx, 0);
    if arr.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create array");
    }
    *result = env_ref.alloc_value(ObjectValue(arr));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_array_with_length(
    env: napi_env,
    length: usize,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let mut cx = env_ref.js_cx();
    let arr = NewArrayObject1(&mut cx, length);
    if arr.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create array");
    }
    *result = env_ref.alloc_value(ObjectValue(arr));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_set_named_property(
    env: napi_env,
    object: napi_value,
    utf8name: *const c_char,
    value: napi_value,
) -> napi_status {
    check_args!(env, utf8name.is_null());
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let val = unwrap_val(value).unwrap_or_else(UndefinedValue);
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let obj_root = obj_val);
    rooted!(in(raw_cx) let val_root = val);
    let ok = JS_SetProperty(&mut cx, obj_root.handle(), utf8name, val_root.handle());
    if !ok {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return (*env).set_error(napi_generic_failure, "Failed to set property");
    }
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_named_property(
    env: napi_env,
    object: napi_value,
    utf8name: *const c_char,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, utf8name.is_null(), result.is_null());
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let obj_root = obj_val);
    rooted!(in(raw_cx) let mut rval = UndefinedValue());
    let ok = JS_GetProperty(&mut cx, obj_root.handle(), utf8name, rval.handle_mut());
    if !ok {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return (*env).set_error(napi_generic_failure, "Failed to get property");
    }
    *result = (*env).alloc_value(rval.get());
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_has_named_property(
    env: napi_env,
    object: napi_value,
    utf8name: *const c_char,
    result: *mut bool,
) -> napi_status {
    check_args!(env, utf8name.is_null(), result.is_null());
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let obj_root = obj_val);
    let mut found = false;
    let ok = JS_HasProperty(&mut cx, obj_root.handle(), utf8name, &mut found);
    if !ok {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return (*env).set_error(napi_generic_failure, "Failed to check property");
    }
    *result = found;
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_set_element(
    env: napi_env,
    object: napi_value,
    index: u32,
    value: napi_value,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let val = unwrap_val(value).unwrap_or_else(UndefinedValue);
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let obj_root = obj_val);
    rooted!(in(raw_cx) let val_root = val);
    let ok = JS_SetElement(&mut cx, obj_root.handle(), index, val_root.handle());
    if !ok {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return (*env).set_error(napi_generic_failure, "Failed to set element");
    }
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_element(
    env: napi_env,
    object: napi_value,
    index: u32,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let obj_root = obj_val);
    rooted!(in(raw_cx) let mut rval = UndefinedValue());
    let ok = JS_GetElement(&mut cx, obj_root.handle(), index, rval.handle_mut());
    if !ok {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return (*env).set_error(napi_generic_failure, "Failed to get element");
    }
    *result = (*env).alloc_value(rval.get());
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_array_length(
    env: napi_env,
    value: napi_value,
    result: *mut u32,
) -> napi_status {
    check_args!(env, result.is_null());
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(value) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_array_expected, "Expected array"),
    };
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let obj_root = obj_val);
    let mut len = 0u32;
    if !GetArrayLength(&mut cx, obj_root.handle(), &mut len) {
        return (*env).set_error(napi_array_expected, "Failed to get array length");
    }
    *result = len;
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_define_properties(
    env: napi_env,
    object: napi_value,
    property_count: usize,
    properties: *const napi_property_descriptor,
) -> napi_status {
    check_args!(env, property_count > 0 && properties.is_null());
    if let Err(st) = (*env).check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let slice = std::slice::from_raw_parts(properties, property_count);

    for desc in slice {
        let raw_cx = (*env).cx;
        let mut cx = (*env).js_cx();
        rooted!(in(raw_cx) let mut name_val = UndefinedValue());
        let name_cstr = if !desc.utf8name.is_null() {
            let cstr = CStr::from_ptr(desc.utf8name).to_owned();
            let s = cstr.to_string_lossy();
            s.as_ref().to_jsval(&mut cx, name_val.handle_mut());
            Some(cstr)
        } else if let Some(nv) = unwrap_val(desc.name) {
            if !nv.is_string() && !nv.is_symbol() {
                return (*env).set_error(napi_name_expected, "Expected property name");
            }
            name_val.set(nv);
            None
        } else {
            return (*env).set_error(napi_name_expected, "Expected property name");
        };

        rooted!(in(raw_cx) let mut id_root = jsapi::jsid::default());
        if !JS_ValueToId(&mut cx, name_val.handle(), id_root.handle_mut()) {
            return (*env).set_error(napi_name_expected, "Failed to convert property key to id");
        }

        let mut attrs: u32 = 0;
        if (desc.attributes & napi_enumerable) != 0 {
            attrs |= jsapi::JSPROP_ENUMERATE as u32;
        }
        if (desc.attributes & napi_configurable) == 0 {
            attrs |= jsapi::JSPROP_PERMANENT as u32;
        }
        if desc.getter.is_none() && desc.setter.is_none() && (desc.attributes & napi_writable) == 0
        {
            attrs |= jsapi::JSPROP_READONLY as u32;
        }

        let fn_name_ptr = name_cstr
            .as_ref()
            .map(|c| c.as_ptr())
            .unwrap_or(c"".as_ptr());

        rooted!(in(raw_cx) let obj_root = obj_val);
        let ok = if desc.getter.is_some() || desc.setter.is_some() {
            rooted!(in(raw_cx) let mut getter_obj = ptr::null_mut::<jsapi::JSObject>());
            if let Some(getter_cb) = desc.getter {
                let mut fn_val: napi_value = ptr::null_mut();
                let st = napi_create_function(
                    env,
                    fn_name_ptr,
                    NAPI_AUTO_LENGTH,
                    Some(getter_cb),
                    desc.data,
                    &mut fn_val,
                );
                if st != napi_ok {
                    return st;
                }
                if let Some(v) = unwrap_val(fn_val) {
                    if v.is_object() {
                        getter_obj.set(v.to_object());
                    }
                }
            }
            rooted!(in(raw_cx) let mut setter_obj = ptr::null_mut::<jsapi::JSObject>());
            if let Some(setter_cb) = desc.setter {
                let mut fn_val: napi_value = ptr::null_mut();
                let st = napi_create_function(
                    env,
                    fn_name_ptr,
                    NAPI_AUTO_LENGTH,
                    Some(setter_cb),
                    desc.data,
                    &mut fn_val,
                );
                if st != napi_ok {
                    return st;
                }
                if let Some(v) = unwrap_val(fn_val) {
                    if v.is_object() {
                        setter_obj.set(v.to_object());
                    }
                }
            }
            jsapi::JS_DefinePropertyById4(
                raw_cx,
                obj_root.handle().into(),
                id_root.handle().into(),
                getter_obj.handle().into(),
                setter_obj.handle().into(),
                attrs,
            )
        } else {
            let prop_val = if desc.method.is_some() {
                let mut fn_val: napi_value = ptr::null_mut();
                let st = napi_create_function(
                    env,
                    fn_name_ptr,
                    NAPI_AUTO_LENGTH,
                    desc.method,
                    desc.data,
                    &mut fn_val,
                );
                if st != napi_ok {
                    return st;
                }
                unwrap_val(fn_val).unwrap_or_else(UndefinedValue)
            } else if !desc.value.is_null() {
                unwrap_val(desc.value).unwrap_or_else(UndefinedValue)
            } else {
                UndefinedValue()
            };
            rooted!(in(raw_cx) let val_root = prop_val);
            jsapi::JS_DefinePropertyById2(
                raw_cx,
                obj_root.handle().into(),
                id_root.handle().into(),
                val_root.handle().into(),
                attrs,
            )
        };

        if !ok {
            if JS_IsExceptionPending(&cx) {
                return (*env).set_error(napi_pending_exception, "Failed to define property");
            }
            return (*env).set_error(napi_generic_failure, "Failed to define property");
        }
    }
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_instanceof(
    env: napi_env,
    object: napi_value,
    constructor: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null object"),
    };
    let ctor_obj = match unwrap_val(constructor) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_function_expected, "Expected constructor"),
    };
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let ctor_root = ctor_obj);
    rooted!(in(raw_cx) let obj_root = obj_val);
    let mut is_inst = false;
    if !JS_HasInstance(&mut cx, ctor_root.handle(), obj_root.handle(), &mut is_inst) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "instanceof failed");
    }
    *result = is_inst;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_is_array(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null napi_value"),
    };
    if !val.is_object() {
        *result = false;
        return env_ref.clear_error();
    }
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let obj_root = val.to_object());
    let mut is_arr = false;
    if !IsArray(&mut cx, obj_root.handle(), &mut is_arr) {
        return env_ref.set_error(napi_generic_failure, "is_array check failed");
    }
    *result = is_arr;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_property_names(
    env: napi_env,
    object: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let obj_ptr = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let obj_root = obj_ptr);
    let mut ids = IdVector::new(&mut cx);
    // Enumerable non-symbol own + prototype property names (matching Node's napi_get_property_names)
    // without touching user-mutable globalThis.Object.keys.
    if !GetPropertyKeys(&mut cx, obj_root.handle(), 0, ids.handle_mut()) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to enumerate properties");
    }
    let len = ids.len();
    let arr = NewArrayObject1(&mut cx, len);
    if arr.is_null() {
        return env_ref.set_error(
            napi_generic_failure,
            "Failed to allocate property names array",
        );
    }
    rooted!(in(raw_cx) let arr_root = arr);
    for idx in 0..len {
        let raw_id = ids[idx];
        rooted!(in(raw_cx) let mut key_val = UndefinedValue());
        if !JS_IdToValue(&cx, raw_id, key_val.handle_mut()) {
            if JS_IsExceptionPending(&cx) {
                return (*env).set_error(napi_pending_exception, "Exception is pending");
            }
            return env_ref.set_error(napi_generic_failure, "Failed to convert property key");
        }
        if !key_val.get().is_string() {
            let s = jsapi::ToStringSlow(raw_cx, key_val.handle().into());
            if s.is_null() {
                if JS_IsExceptionPending(&cx) {
                    return (*env).set_error(napi_pending_exception, "Exception is pending");
                }
                return env_ref.set_error(napi_generic_failure, "Failed to stringify property key");
            }
            key_val.set(mozjs::jsval::StringValue(&*s));
        }
        if !JS_SetElement(&mut cx, arr_root.handle(), idx as u32, key_val.handle()) {
            if JS_IsExceptionPending(&cx) {
                return (*env).set_error(napi_pending_exception, "Exception is pending");
            }
            return env_ref.set_error(
                napi_generic_failure,
                "Failed to populate property names array",
            );
        }
    }
    *result = env_ref.alloc_value(ObjectValue(arr_root.get()));
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_set_property(
    env: napi_env,
    object: napi_value,
    key: napi_value,
    value: napi_value,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let obj = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let key_val = match unwrap_val(key) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null key"),
    };
    let val = unwrap_val(value).unwrap_or_else(UndefinedValue);
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let obj_root = obj);
    rooted!(in(raw_cx) let key_root = key_val);
    rooted!(in(raw_cx) let val_root = val);
    rooted!(in(raw_cx) let mut id = jsapi::PropertyKey { asBits_: 0 });
    if !JS_ValueToId(&mut cx, key_root.handle(), id.handle_mut()) {
        return env_ref.set_error(napi_generic_failure, "Failed to convert key to property id");
    }
    if !JS_SetPropertyById(&mut cx, obj_root.handle(), id.handle(), val_root.handle()) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to set property");
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_property(
    env: napi_env,
    object: napi_value,
    key: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let obj = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let key_val = match unwrap_val(key) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null key"),
    };
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let obj_root = obj);
    rooted!(in(raw_cx) let key_root = key_val);
    rooted!(in(raw_cx) let mut id = jsapi::PropertyKey { asBits_: 0 });
    if !JS_ValueToId(&mut cx, key_root.handle(), id.handle_mut()) {
        return env_ref.set_error(napi_generic_failure, "Failed to convert key to property id");
    }
    rooted!(in(raw_cx) let mut rval = UndefinedValue());
    if !JS_GetPropertyById(&mut cx, obj_root.handle(), id.handle(), rval.handle_mut()) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to get property");
    }
    *result = env_ref.alloc_value(rval.get());
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_has_property(
    env: napi_env,
    object: napi_value,
    key: napi_value,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let obj = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let key_val = match unwrap_val(key) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null key"),
    };
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let obj_root = obj);
    rooted!(in(raw_cx) let key_root = key_val);
    rooted!(in(raw_cx) let mut id = jsapi::PropertyKey { asBits_: 0 });
    if !JS_ValueToId(&mut cx, key_root.handle(), id.handle_mut()) {
        return env_ref.set_error(napi_generic_failure, "Failed to convert key to property id");
    }
    let mut found = false;
    if !JS_HasPropertyById(&mut cx, obj_root.handle(), id.handle(), &mut found) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to check property");
    }
    *result = found;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_delete_property(
    env: napi_env,
    object: napi_value,
    key: napi_value,
    result: *mut bool,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    if let Err(st) = env_ref.check_pending_exception() {
        return st;
    }
    let obj = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let key_val = match unwrap_val(key) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null key"),
    };
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let obj_root = obj);
    rooted!(in(raw_cx) let key_root = key_val);
    rooted!(in(raw_cx) let mut id = jsapi::PropertyKey { asBits_: 0 });
    if !JS_ValueToId(&mut cx, key_root.handle(), id.handle_mut()) {
        return env_ref.set_error(napi_generic_failure, "Failed to convert key to property id");
    }
    let mut deleted = jsapi::ObjectOpResult { code_: 0 };
    if !JS_DeletePropertyById(&mut cx, obj_root.handle(), id.handle(), &mut deleted) {
        if JS_IsExceptionPending(&cx) {
            return (*env).set_error(napi_pending_exception, "Exception is pending");
        }
        return env_ref.set_error(napi_generic_failure, "Failed to delete property");
    }
    if !result.is_null() {
        *result = deleted.code_ == 0;
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_define_class(
    env: napi_env,
    utf8name: *const c_char,
    length: usize,
    constructor: napi_callback,
    data: *mut c_void,
    property_count: usize,
    properties: *const napi_property_descriptor,
    result: *mut napi_value,
) -> napi_status {
    check_args!(
        env,
        constructor.is_none(),
        result.is_null(),
        property_count > 0 && properties.is_null()
    );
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
        cb: constructor.unwrap(),
        data,
    });

    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    let fun = NewFunctionWithReserved(
        &mut cx,
        Some(napi_js_trampoline),
        0,
        jsapi::JSFUN_CONSTRUCTOR,
        name_cstr.as_ptr(),
    );
    if fun.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create constructor");
    }
    rooted!(in(raw_cx) let fun_obj = jsapi::JS_GetFunctionObject(fun));
    if fun_obj.get().is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to get constructor object");
    }
    rooted!(in(raw_cx) let id_val = DoubleValue(cb_id as f64));
    jsapi::js::SetFunctionNativeReserved(fun_obj.get(), 0, &id_val.get());

    rooted!(in(raw_cx) let mut proto_val = UndefinedValue());
    if !JS_GetProperty(
        &mut cx,
        fun_obj.handle(),
        c"prototype".as_ptr(),
        proto_val.handle_mut(),
    ) {
        return env_ref.set_error(napi_generic_failure, "Failed to get constructor prototype");
    }
    let proto_obj = if proto_val.get().is_object() {
        proto_val.get().to_object()
    } else {
        let p = JS_NewPlainObject(&mut cx);
        if p.is_null() {
            return env_ref.set_error(napi_generic_failure, "Failed to allocate class prototype");
        }
        rooted!(in(raw_cx) let p_val = ObjectValue(p));
        if !JS_SetProperty(
            &mut cx,
            fun_obj.handle(),
            c"prototype".as_ptr(),
            p_val.handle(),
        ) {
            return env_ref.set_error(napi_generic_failure, "Failed to set class prototype");
        }
        p
    };

    let ctor_napi = env_ref.alloc_value(ObjectValue(fun_obj.get()));
    let proto_napi = env_ref.alloc_value(ObjectValue(proto_obj));

    if property_count > 0 {
        let slice = std::slice::from_raw_parts(properties, property_count);
        for desc in slice {
            let target = if (desc.attributes & napi_static) != 0 {
                ctor_napi
            } else {
                proto_napi
            };
            let st =
                napi_define_properties(env, target, 1, desc as *const napi_property_descriptor);
            if st != napi_ok {
                return st;
            }
        }
    }

    *result = ctor_napi;
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_wrap(
    env: napi_env,
    js_object: napi_value,
    native_object: *mut c_void,
    finalize_cb: napi_finalize,
    finalize_hint: *mut c_void,
    result: *mut napi_ref,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let obj = match unwrap_val(js_object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    match env_ref.get_wrap_id(obj) {
        Ok(Some(_)) => return env_ref.set_error(napi_invalid_arg, "Object is already wrapped"),
        Ok(None) => {}
        Err(st) => return st,
    }
    let wrap_id = env_ref.next_wrap_id.get();
    env_ref.next_wrap_id.set(wrap_id.wrapping_add(1));
    let record = Rc::new(NapiWrapRecord {
        wrap_id,
        native_object,
        finalize_cb,
        finalize_hint,
        env_ptr: env,
        env_alive: Rc::clone(&env_ref.env_alive),
        finalized: Cell::new(false),
    });
    if let Err(st) = env_ref.set_wrap_record(obj, Some(Rc::clone(&record))) {
        return st;
    }
    env_ref.wraps.borrow_mut().insert(wrap_id, record);
    if !result.is_null() {
        let st = napi_create_reference(env, js_object, 0, result);
        if st != napi_ok {
            return st;
        }
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_unwrap(
    env: napi_env,
    js_object: napi_value,
    result: *mut *mut c_void,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let obj = match unwrap_val(js_object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let wrap_id = match env_ref.get_wrap_id(obj) {
        Ok(Some(id)) => id,
        Ok(None) => {
            return env_ref.set_error(napi_invalid_arg, "Object has no wrapped native pointer")
        }
        Err(st) => return st,
    };
    let found = env_ref
        .wraps
        .borrow()
        .get(&wrap_id)
        .filter(|entry| !entry.finalized.get())
        .map(|entry| entry.native_object);
    match found {
        Some(ptr) => {
            *result = ptr;
            env_ref.clear_error()
        }
        None => env_ref.set_error(napi_invalid_arg, "Wrapped native pointer not found"),
    }
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_remove_wrap(
    env: napi_env,
    js_object: napi_value,
    result: *mut *mut c_void,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let obj = match unwrap_val(js_object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return env_ref.set_error(napi_object_expected, "Expected object"),
    };
    let wrap_id = match env_ref.get_wrap_id(obj) {
        Ok(Some(id)) => id,
        Ok(None) => {
            return env_ref.set_error(napi_invalid_arg, "Object has no wrapped native pointer")
        }
        Err(st) => return st,
    };
    let entry = env_ref.wraps.borrow_mut().remove(&wrap_id);
    if let Err(st) = env_ref.set_wrap_record(obj, None) {
        return st;
    }
    match entry {
        Some(e) => {
            e.finalized.set(true);
            if !result.is_null() {
                *result = e.native_object;
            }
            env_ref.clear_error()
        }
        None => env_ref.set_error(napi_invalid_arg, "Wrapped native pointer not found"),
    }
}
