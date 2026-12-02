//! N-API handle scopes and value references (`napi_handle_scope`, `napi_ref`).

use std::ptr;

use mozjs::gc::RootedTraceableBox;
use mozjs::jsapi::Heap;
use mozjs::jsval::ObjectValue;

use super::{
    check_args, napi_env, napi_escapable_handle_scope, napi_generic_failure, napi_handle_scope,
    napi_invalid_arg, napi_ref, napi_status, napi_value, unwrap_val, NapiRefImpl,
};

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_open_handle_scope(
    env: napi_env,
    result: *mut napi_handle_scope,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    *result = env_ref.push_scope(false);
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_close_handle_scope(
    env: napi_env,
    scope: napi_handle_scope,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    (*env).pop_scope(scope)
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_open_escapable_handle_scope(
    env: napi_env,
    result: *mut napi_escapable_handle_scope,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    *result = env_ref.push_scope(true);
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_close_escapable_handle_scope(
    env: napi_env,
    scope: napi_escapable_handle_scope,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    (*env).pop_scope(scope)
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_escape_handle(
    env: napi_env,
    scope: napi_escapable_handle_scope,
    escapee: napi_value,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, escapee.is_null(), result.is_null());
    let env_ref = &*env;
    match env_ref.escape_handle(scope, escapee) {
        Ok(raw) => {
            *result = raw;
            env_ref.clear_error()
        }
        Err(st) => st,
    }
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_create_reference(
    env: napi_env,
    value: napi_value,
    initial_refcount: u32,
    result: *mut napi_ref,
) -> napi_status {
    check_args!(env, result.is_null());
    let env_ref = &*env;
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return env_ref.set_error(napi_invalid_arg, "Null napi_value"),
    };
    let (strong, weak, primitive_fallback) = if initial_refcount > 0 {
        (
            Some(RootedTraceableBox::from_box(Heap::boxed(val))),
            None,
            None,
        )
    } else if val.is_object() {
        let slot = env_ref.register_weak_object(val.to_object());
        (None, Some(slot), None)
    } else {
        (None, None, Some(val))
    };
    let r = Box::new(NapiRefImpl {
        refcount: initial_refcount,
        strong,
        weak,
        primitive_fallback,
    });
    *result = Box::into_raw(r);
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_delete_reference(env: napi_env, ref_ptr: napi_ref) -> napi_status {
    check_args!(env, ref_ptr.is_null());
    drop(Box::from_raw(ref_ptr));
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_reference_ref(
    env: napi_env,
    ref_ptr: napi_ref,
    result: *mut u32,
) -> napi_status {
    check_args!(env, ref_ptr.is_null());
    let r = &mut *ref_ptr;
    r.refcount = r.refcount.saturating_add(1);
    if r.refcount == 1 && r.strong.is_none() {
        if let Some(weak) = r.weak.take() {
            let ptr = (*weak.obj.get()).get();
            if !ptr.is_null() {
                r.strong = Some(RootedTraceableBox::from_box(Heap::boxed(ObjectValue(ptr))));
            }
        } else if let Some(prim) = r.primitive_fallback.take() {
            r.strong = Some(RootedTraceableBox::from_box(Heap::boxed(prim)));
        }
    }
    if !result.is_null() {
        *result = r.refcount;
    }
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_reference_unref(
    env: napi_env,
    ref_ptr: napi_ref,
    result: *mut u32,
) -> napi_status {
    check_args!(env, ref_ptr.is_null());
    let env_ref = &*env;
    let r = &mut *ref_ptr;
    if r.refcount == 0 {
        return env_ref.set_error(
            napi_generic_failure,
            "Cannot unref a reference whose refcount is already 0",
        );
    }
    r.refcount -= 1;
    if r.refcount == 0 {
        if let Some(strong) = r.strong.take() {
            let val = strong.get();
            if val.is_object() {
                r.weak = Some(env_ref.register_weak_object(val.to_object()));
            } else {
                r.primitive_fallback = Some(val);
            }
        }
    }
    if !result.is_null() {
        *result = r.refcount;
    }
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_reference_value(
    env: napi_env,
    ref_ptr: napi_ref,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, ref_ptr.is_null(), result.is_null());
    let r = &*ref_ptr;
    let val_opt = if let Some(ref strong) = r.strong {
        Some(strong.get())
    } else if let Some(ref weak) = r.weak {
        let ptr = (*weak.obj.get()).get();
        if ptr.is_null() {
            None
        } else {
            Some(ObjectValue(ptr))
        }
    } else {
        r.primitive_fallback
    };
    *result = match val_opt {
        Some(val) => (*env).alloc_value(val),
        None => ptr::null_mut(),
    };
    (*env).clear_error()
}
