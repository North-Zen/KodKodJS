//! Node-API (N-API) C ABI implementation for loading `.node` native addons via `libloading`.

#![allow(non_camel_case_types)]
#![allow(non_upper_case_globals)]

use libloading::Library;
use mozjs::context::JSContext;
use mozjs::conversions::{jsstr_to_string, ToJSValConvertible};
use mozjs::gc::RootedTraceableBox;
use mozjs::jsapi::{self, Heap, JS_CallArgsFromVp, JS_GetFunctionObject, JS_ObjectIsFunction};
use mozjs::jsval::{BooleanValue, DoubleValue, Int32Value, JSVal, NullValue, ObjectValue, UndefinedValue};
use mozjs::rooted;
use mozjs::rust::wrappers2::{
    Construct, CurrentGlobalOrNull, GetArrayLength, JS_ClearPendingException, JS_DefineProperty,
    JS_GetElement, JS_GetPendingException, JS_GetProperty, JS_HasProperty, JS_IsExceptionPending,
    JS_NewPlainObject, JS_SetElement, JS_SetPendingException, JS_SetProperty, NewArrayObject1,
    NewFunctionWithReserved,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::path::Path;
use std::ptr::{self, NonNull};

// ============================================================================
// N-API C Types & Constants
// ============================================================================

pub type napi_status = c_int;
pub const napi_ok: napi_status = 0;
pub const napi_invalid_arg: napi_status = 1;
pub const napi_object_expected: napi_status = 2;
pub const napi_string_expected: napi_status = 3;
pub const napi_name_expected: napi_status = 4;
pub const napi_function_expected: napi_status = 5;
pub const napi_number_expected: napi_status = 6;
pub const napi_boolean_expected: napi_status = 7;
pub const napi_array_expected: napi_status = 8;
pub const napi_generic_failure: napi_status = 9;
pub const napi_pending_exception: napi_status = 10;
pub const napi_cancelled: napi_status = 11;
pub const napi_escape_called_twice: napi_status = 12;
pub const napi_handle_scope_mismatch: napi_status = 13;

pub type napi_valuetype = c_int;
pub const napi_undefined: napi_valuetype = 0;
pub const napi_null: napi_valuetype = 1;
pub const napi_boolean: napi_valuetype = 2;
pub const napi_number: napi_valuetype = 3;
pub const napi_string: napi_valuetype = 4;
pub const napi_symbol: napi_valuetype = 5;
pub const napi_object: napi_valuetype = 6;
pub const napi_function: napi_valuetype = 7;
pub const napi_external: napi_valuetype = 8;
pub const napi_bigint: napi_valuetype = 9;

pub type napi_property_attributes = c_uint;
pub const napi_default: napi_property_attributes = 0;
pub const napi_writable: napi_property_attributes = 1 << 0;
pub const napi_enumerable: napi_property_attributes = 1 << 1;
pub const napi_configurable: napi_property_attributes = 1 << 2;

pub const NAPI_AUTO_LENGTH: usize = usize::MAX;

#[repr(C)]
pub struct NapiValueBox {
    rooted: RootedTraceableBox<Heap<JSVal>>,
}

pub type napi_value = *mut NapiValueBox;
pub type napi_env = *mut NapiEnvImpl;
pub type napi_ref = *mut NapiRefImpl;
pub type napi_handle_scope = *mut c_void;
pub type napi_escapable_handle_scope = *mut c_void;
pub type napi_callback_info = *mut NapiCallbackInfoImpl;

pub type napi_callback =
    Option<unsafe extern "C" fn(env: napi_env, info: napi_callback_info) -> napi_value>;
pub type napi_addon_register_func =
    Option<unsafe extern "C" fn(env: napi_env, exports: napi_value) -> napi_value>;

#[repr(C)]
pub struct napi_property_descriptor {
    pub utf8name: *const c_char,
    pub name: napi_value,
    pub method: napi_callback,
    pub getter: napi_callback,
    pub setter: napi_callback,
    pub value: napi_value,
    pub attributes: napi_property_attributes,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct napi_extended_error_info {
    pub error_message: *const c_char,
    pub engine_reserved: *mut c_void,
    pub engine_error_code: u32,
    pub error_code: napi_status,
}

#[repr(C)]
pub struct napi_module {
    pub nm_version: c_int,
    pub nm_flags: c_uint,
    pub nm_filename: *const c_char,
    pub nm_register_func: napi_addon_register_func,
    pub nm_modname: *const c_char,
    pub nm_priv: *mut c_void,
    pub reserved: [*mut c_void; 4],
}

pub struct NapiRefImpl {
    rooted: RootedTraceableBox<Heap<JSVal>>,
    #[allow(dead_code)]
    refcount: u32,
}

pub struct NapiCallbackInfoImpl {
    argc: usize,
    argv: Vec<napi_value>,
    this_arg: napi_value,
    data: *mut c_void,
}

struct NapiScope {
    values: Vec<Box<NapiValueBox>>,
    escapable: bool,
    escaped: bool,
}

#[derive(Clone, Copy)]
struct NapiCallbackEntry {
    env: napi_env,
    cb: unsafe extern "C" fn(napi_env, napi_callback_info) -> napi_value,
    data: *mut c_void,
}

pub struct NapiEnvImpl {
    cx: *mut jsapi::JSContext,
    scopes: Vec<NapiScope>,
    last_error: napi_extended_error_info,
    last_error_msg: CString,
    callbacks: HashMap<u32, NapiCallbackEntry>,
    next_cb_id: u32,
}

impl NapiEnvImpl {
    fn new(cx: *mut jsapi::JSContext) -> Self {
        Self {
            cx,
            scopes: Vec::new(),
            last_error: napi_extended_error_info {
                error_message: ptr::null(),
                engine_reserved: ptr::null_mut(),
                engine_error_code: 0,
                error_code: napi_ok,
            },
            last_error_msg: CString::new("").unwrap(),
            callbacks: HashMap::new(),
            next_cb_id: 1,
        }
    }

    fn set_error(&mut self, code: napi_status, msg: &str) -> napi_status {
        self.last_error_msg = CString::new(msg).unwrap_or_else(|_| CString::new("N-API error").unwrap());
        self.last_error.error_message = self.last_error_msg.as_ptr();
        self.last_error.error_code = code;
        code
    }

    fn clear_error(&mut self) -> napi_status {
        self.last_error.error_message = ptr::null();
        self.last_error.error_code = napi_ok;
        napi_ok
    }

    fn push_scope(&mut self, escapable: bool) -> *mut c_void {
        self.scopes.push(NapiScope {
            values: Vec::new(),
            escapable,
            escaped: false,
        });
        self.scopes.len() as *mut c_void
    }

    fn pop_scope(&mut self, scope: *mut c_void) -> napi_status {
        let expected_len = scope as usize;
        if expected_len == 0 || self.scopes.len() != expected_len {
            return self.set_error(napi_handle_scope_mismatch, "Handle scope mismatch");
        }
        self.scopes.pop();
        napi_ok
    }

    unsafe fn alloc_value(&mut self, val: JSVal) -> napi_value {
        let boxed = Box::new(NapiValueBox {
            rooted: RootedTraceableBox::from_box(Heap::boxed(val)),
        });
        let raw = &*boxed as *const NapiValueBox as *mut NapiValueBox;
        if let Some(top) = self.scopes.last_mut() {
            top.values.push(boxed);
        } else {
            self.scopes.push(NapiScope {
                values: vec![boxed],
                escapable: false,
                escaped: false,
            });
        }
        raw
    }

    unsafe fn js_cx(&self) -> JSContext {
        JSContext::from_ptr(NonNull::new_unchecked(self.cx))
    }
}

thread_local! {
    static NAPI_ENVS: RefCell<HashMap<usize, *mut NapiEnvImpl>> = RefCell::new(HashMap::new());
    static LAST_REGISTERED_MODULE: RefCell<Option<*const napi_module>> = const { RefCell::new(None) };
    static LOADED_LIBRARIES: RefCell<Vec<Library>> = const { RefCell::new(Vec::new()) };
}

fn get_or_create_env(cx: *mut jsapi::JSContext) -> napi_env {
    NAPI_ENVS.with(|envs| {
        let mut map = envs.borrow_mut();
        if let Some(&env) = map.get(&(cx as usize)) {
            return env;
        }
        let env = Box::into_raw(Box::new(NapiEnvImpl::new(cx)));
        map.insert(cx as usize, env);
        env
    })
}

unsafe fn unwrap_val(v: napi_value) -> Option<JSVal> {
    if v.is_null() {
        None
    } else {
        Some((*v).rooted.get())
    }
}

unsafe fn make_js_error(env: &mut NapiEnvImpl, ctor_name: &[u8], msg: *const c_char, code: *const c_char) -> JSVal {
    let raw_cx = env.cx;
    let mut cx = env.js_cx();
    let msg_str = if msg.is_null() {
        String::new()
    } else {
        CStr::from_ptr(msg).to_string_lossy().into_owned()
    };
    rooted!(in(raw_cx) let global = CurrentGlobalOrNull(&cx));
    rooted!(in(raw_cx) let mut ctor_val = UndefinedValue());
    if !global.get().is_null() {
        JS_GetProperty(
            &mut cx,
            global.handle(),
            ctor_name.as_ptr() as *const c_char,
            ctor_val.handle_mut(),
        );
    }
    rooted!(in(raw_cx) let mut msg_val = UndefinedValue());
    msg_str.to_jsval(&mut cx, msg_val.handle_mut());

    rooted!(in(raw_cx) let mut err_obj = ptr::null_mut::<jsapi::JSObject>());
    if ctor_val.get().is_object() {
        rooted!(in(raw_cx) let new_target = ctor_val.get().to_object());
        let args_arr = [msg_val.get()];
        let args = jsapi::HandleValueArray {
            length_: 1,
            elements_: args_arr.as_ptr() as *mut JSVal,
        };
        let _ = Construct(&mut cx, ctor_val.handle(), new_target.handle(), &args, err_obj.handle_mut());
    }
    if err_obj.get().is_null() {
        err_obj.set(JS_NewPlainObject(&mut cx));
        let _ = JS_SetProperty(
            &mut cx,
            err_obj.handle(),
            b"message\0".as_ptr() as *const c_char,
            msg_val.handle(),
        );
    }
    if !code.is_null() {
        let code_str = CStr::from_ptr(code).to_string_lossy().into_owned();
        rooted!(in(raw_cx) let mut code_val = UndefinedValue());
        code_str.to_jsval(&mut cx, code_val.handle_mut());
        let _ = JS_SetProperty(
            &mut cx,
            err_obj.handle(),
            b"code\0".as_ptr() as *const c_char,
            code_val.handle(),
        );
    }
    ObjectValue(err_obj.get())
}

// ============================================================================
// JS -> N-API Callback Trampoline
// ============================================================================

unsafe extern "C" fn napi_js_trampoline(
    raw_cx: *mut jsapi::JSContext,
    argc: c_uint,
    vp: *mut JSVal,
) -> bool {
    let mut cx = JSContext::from_ptr(NonNull::new_unchecked(raw_cx));
    let args = JS_CallArgsFromVp(argc, vp);

    rooted!(in(raw_cx) let callee = args.callee());
    rooted!(in(raw_cx) let mut cb_id_val = UndefinedValue());
    let ok = JS_GetProperty(
        &mut cx,
        callee.handle(),
        b"__kod_napi_id\0".as_ptr() as *const c_char,
        cb_id_val.handle_mut(),
    );
    if !ok || !cb_id_val.get().is_number() {
        *vp = UndefinedValue();
        return true;
    }
    let cb_id = cb_id_val.get().to_number() as u32;
    let env_ptr = get_or_create_env(raw_cx);
    let env = &mut *env_ptr;

    let entry = match env.callbacks.get(&cb_id).copied() {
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
    let this_val = args.thisv().get();
    let this_arg = env.alloc_value(this_val);

    let mut cb_info = NapiCallbackInfoImpl {
        argc: argc as usize,
        argv,
        this_arg,
        data: entry.data,
    };

    let ret = (entry.cb)(entry.env, &mut cb_info as *mut NapiCallbackInfoImpl);

    let pending = JS_IsExceptionPending(&cx);
    if pending {
        let _ = env.pop_scope(scope);
        return false;
    }

    let ret_val = unwrap_val(ret).unwrap_or_else(UndefinedValue);
    *vp = ret_val;
    let _ = env.pop_scope(scope);
    true
}

// ============================================================================
// Native `dlopen` Entrypoint for KodKodJS
// ============================================================================

/// Load a `.node` N-API shared library and initialize it against `exports_obj`.
pub unsafe fn dlopen_node_addon(
    raw_cx: *mut jsapi::JSContext,
    filename: &str,
    exports_obj: *mut jsapi::JSObject,
) -> Result<JSVal, String> {
    let path = Path::new(filename);
    if !path.exists() {
        return Err(format!("Cannot find native addon '{}'", filename));
    }

    LAST_REGISTERED_MODULE.with(|slot| *slot.borrow_mut() = None);

    let lib = Library::new(path).map_err(|e| format!("dlopen('{}') failed: {}", filename, e))?;

    let registered_mod = LAST_REGISTERED_MODULE.with(|slot| slot.borrow_mut().take());

    let register_fn: unsafe extern "C" fn(napi_env, napi_value) -> napi_value =
        if let Some(mod_ptr) = registered_mod {
            if mod_ptr.is_null() {
                return Err(format!("Addon '{}' registered a null napi_module", filename));
            }
            match (*mod_ptr).nm_register_func {
                Some(f) => f,
                None => {
                    return Err(format!("Addon '{}' has no nm_register_func", filename));
                }
            }
        } else {
            let sym: libloading::Symbol<unsafe extern "C" fn(napi_env, napi_value) -> napi_value> =
                lib.get(b"napi_register_module_v1\0")
                    .map_err(|e| format!("Addon '{}' did not call napi_module_register and has no napi_register_module_v1: {}", filename, e))?;
            *sym
        };

    LOADED_LIBRARIES.with(|libs| libs.borrow_mut().push(lib));

    let env_ptr = get_or_create_env(raw_cx);
    let env = &mut *env_ptr;
    let scope = env.push_scope(false);

    let exports_val = env.alloc_value(ObjectValue(exports_obj));
    let result_val = register_fn(env_ptr, exports_val);

    let cx = JSContext::from_ptr(NonNull::new_unchecked(raw_cx));
    if JS_IsExceptionPending(&cx) {
        let _ = env.pop_scope(scope);
        return Err("Exception thrown during native addon initialization".to_string());
    }

    let js_res = unwrap_val(result_val).unwrap_or_else(|| ObjectValue(exports_obj));
    let _ = env.pop_scope(scope);
    Ok(js_res)
}

// ============================================================================
// N-API C ABI Exported Functions
// ============================================================================

#[no_mangle]
pub unsafe extern "C" fn napi_module_register(mod_ptr: *const napi_module) {
    LAST_REGISTERED_MODULE.with(|slot| {
        *slot.borrow_mut() = Some(mod_ptr);
    });
}

#[no_mangle]
pub unsafe extern "C" fn napi_open_handle_scope(
    env: napi_env,
    result: *mut napi_handle_scope,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
    *result = env_ref.push_scope(false);
    env_ref.clear_error()
}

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

#[no_mangle]
pub unsafe extern "C" fn napi_open_escapable_handle_scope(
    env: napi_env,
    result: *mut napi_escapable_handle_scope,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
    *result = env_ref.push_scope(true);
    env_ref.clear_error()
}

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

#[no_mangle]
pub unsafe extern "C" fn napi_escape_handle(
    env: napi_env,
    scope: napi_escapable_handle_scope,
    escapee: napi_value,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() || escapee.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
    let idx = scope as usize;
    if idx == 0 || idx > env_ref.scopes.len() {
        return env_ref.set_error(napi_handle_scope_mismatch, "Escapable scope mismatch");
    }
    let s = &mut env_ref.scopes[idx - 1];
    if !s.escapable {
        return env_ref.set_error(napi_handle_scope_mismatch, "Scope is not escapable");
    }
    if s.escaped {
        return env_ref.set_error(napi_escape_called_twice, "napi_escape_handle called twice");
    }
    s.escaped = true;
    let val = (*escapee).rooted.get();
    let boxed = Box::new(NapiValueBox {
        rooted: RootedTraceableBox::from_box(Heap::boxed(val)),
    });
    let raw = &*boxed as *const NapiValueBox as *mut NapiValueBox;
    if idx >= 2 {
        env_ref.scopes[idx - 2].values.push(boxed);
    } else {
        env_ref.scopes[0].values.push(boxed);
    }
    *result = raw;
    env_ref.clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_undefined(env: napi_env, result: *mut napi_value) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    *result = (*env).alloc_value(UndefinedValue());
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_null(env: napi_env, result: *mut napi_value) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    *result = (*env).alloc_value(NullValue());
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_boolean(
    env: napi_env,
    value: bool,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    *result = (*env).alloc_value(BooleanValue(value));
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_global(env: napi_env, result: *mut napi_value) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
    let cx = env_ref.js_cx();
    let global = CurrentGlobalOrNull(&cx);
    if global.is_null() {
        return env_ref.set_error(napi_generic_failure, "No global object");
    }
    *result = env_ref.alloc_value(ObjectValue(global));
    env_ref.clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_create_int32(
    env: napi_env,
    value: i32,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    *result = (*env).alloc_value(Int32Value(value));
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_create_uint32(
    env: napi_env,
    value: u32,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let jsval = if value <= i32::MAX as u32 {
        Int32Value(value as i32)
    } else {
        DoubleValue(value as f64)
    };
    *result = (*env).alloc_value(jsval);
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_create_int64(
    env: napi_env,
    value: i64,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    *result = (*env).alloc_value(DoubleValue(value as f64));
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_create_double(
    env: napi_env,
    value: f64,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    *result = (*env).alloc_value(DoubleValue(value));
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_create_string_utf8(
    env: napi_env,
    str_ptr: *const c_char,
    length: usize,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() || (str_ptr.is_null() && length != 0) {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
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

#[no_mangle]
pub unsafe extern "C" fn napi_create_object(env: napi_env, result: *mut napi_value) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
    let mut cx = env_ref.js_cx();
    let obj = JS_NewPlainObject(&mut cx);
    if obj.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create object");
    }
    *result = env_ref.alloc_value(ObjectValue(obj));
    env_ref.clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_create_array(env: napi_env, result: *mut napi_value) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
    let mut cx = env_ref.js_cx();
    let arr = NewArrayObject1(&mut cx, 0);
    if arr.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create array");
    }
    *result = env_ref.alloc_value(ObjectValue(arr));
    env_ref.clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_create_array_with_length(
    env: napi_env,
    length: usize,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
    let mut cx = env_ref.js_cx();
    let arr = NewArrayObject1(&mut cx, length);
    if arr.is_null() {
        return env_ref.set_error(napi_generic_failure, "Failed to create array");
    }
    *result = env_ref.alloc_value(ObjectValue(arr));
    env_ref.clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_create_function(
    env: napi_env,
    utf8name: *const c_char,
    length: usize,
    cb: napi_callback,
    data: *mut c_void,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() || cb.is_none() {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
    let name_cstr = if utf8name.is_null() {
        CString::new("").unwrap()
    } else if length == NAPI_AUTO_LENGTH {
        CStr::from_ptr(utf8name).to_owned()
    } else {
        let bytes = std::slice::from_raw_parts(utf8name as *const u8, length);
        CString::new(bytes).unwrap_or_else(|_| CString::new("").unwrap())
    };

    let cb_id = env_ref.next_cb_id;
    env_ref.next_cb_id = env_ref.next_cb_id.wrapping_add(1);
    env_ref.callbacks.insert(
        cb_id,
        NapiCallbackEntry {
            env,
            cb: cb.unwrap(),
            data,
        },
    );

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
    let _ = JS_DefineProperty(
        &mut cx,
        fun_obj.handle(),
        b"__kod_napi_id\0".as_ptr() as *const c_char,
        id_val.handle(),
        0,
    );

    *result = env_ref.alloc_value(ObjectValue(fun_obj.get()));
    env_ref.clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_create_error(
    env: napi_env,
    code: napi_value,
    msg: napi_value,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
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
            Some(CString::new(jsstr_to_string(&cx, NonNull::new_unchecked(cv.to_string()))).unwrap_or_default())
        } else {
            None
        }
    } else {
        None
    };
    let err_val = make_js_error(
        env_ref,
        b"Error\0",
        msg_cstr.as_ptr(),
        code_cstr.as_ref().map(|c| c.as_ptr()).unwrap_or(ptr::null()),
    );
    *result = env_ref.alloc_value(err_val);
    env_ref.clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_create_type_error(
    env: napi_env,
    code: napi_value,
    msg: napi_value,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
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
            Some(CString::new(jsstr_to_string(&cx, NonNull::new_unchecked(cv.to_string()))).unwrap_or_default())
        } else {
            None
        }
    } else {
        None
    };
    let err_val = make_js_error(
        env_ref,
        b"TypeError\0",
        msg_cstr.as_ptr(),
        code_cstr.as_ref().map(|c| c.as_ptr()).unwrap_or(ptr::null()),
    );
    *result = env_ref.alloc_value(err_val);
    env_ref.clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_typeof(
    env: napi_env,
    value: napi_value,
    result: *mut napi_valuetype,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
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

#[no_mangle]
pub unsafe extern "C" fn napi_get_value_int32(
    env: napi_env,
    value: napi_value,
    result: *mut i32,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let val = match unwrap_val(value) {
        Some(v) if v.is_number() => v,
        _ => return (*env).set_error(napi_number_expected, "Expected number"),
    };
    *result = if val.is_int32() {
        val.to_int32()
    } else {
        val.to_number() as i32
    };
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_value_uint32(
    env: napi_env,
    value: napi_value,
    result: *mut u32,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let val = match unwrap_val(value) {
        Some(v) if v.is_number() => v,
        _ => return (*env).set_error(napi_number_expected, "Expected number"),
    };
    *result = if val.is_int32() {
        val.to_int32() as u32
    } else {
        val.to_number() as u32
    };
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_value_int64(
    env: napi_env,
    value: napi_value,
    result: *mut i64,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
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

#[no_mangle]
pub unsafe extern "C" fn napi_get_value_double(
    env: napi_env,
    value: napi_value,
    result: *mut f64,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let val = match unwrap_val(value) {
        Some(v) if v.is_number() => v,
        _ => return (*env).set_error(napi_number_expected, "Expected number"),
    };
    *result = val.to_number();
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_value_bool(
    env: napi_env,
    value: napi_value,
    result: *mut bool,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let val = match unwrap_val(value) {
        Some(v) if v.is_boolean() => v,
        _ => return (*env).set_error(napi_boolean_expected, "Expected boolean"),
    };
    *result = val.to_boolean();
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_value_string_utf8(
    env: napi_env,
    value: napi_value,
    buf: *mut c_char,
    bufsize: usize,
    result: *mut usize,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let val = match unwrap_val(value) {
        Some(v) if v.is_string() => v,
        _ => return (*env).set_error(napi_string_expected, "Expected string"),
    };
    let cx = (*env).js_cx();
    let s = jsstr_to_string(&cx, NonNull::new_unchecked(val.to_string()));
    let bytes = s.as_bytes();
    if buf.is_null() {
        if !result.is_null() {
            *result = bytes.len();
        }
    } else if bufsize > 0 {
        let to_copy = bytes.len().min(bufsize - 1);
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

#[no_mangle]
pub unsafe extern "C" fn napi_get_cb_info(
    env: napi_env,
    cbinfo: napi_callback_info,
    argc: *mut usize,
    argv: *mut napi_value,
    this_arg: *mut napi_value,
    data: *mut *mut c_void,
) -> napi_status {
    if env.is_null() || cbinfo.is_null() {
        return napi_invalid_arg;
    }
    let info = &*cbinfo;
    if !argc.is_null() {
        let max_args = *argc;
        let to_copy = max_args.min(info.argc);
        if !argv.is_null() {
            for i in 0..to_copy {
                *argv.add(i) = info.argv[i];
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

#[no_mangle]
pub unsafe extern "C" fn napi_set_named_property(
    env: napi_env,
    object: napi_value,
    utf8name: *const c_char,
    value: napi_value,
) -> napi_status {
    if env.is_null() || utf8name.is_null() {
        return napi_invalid_arg;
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
        return (*env).set_error(napi_generic_failure, "Failed to set property");
    }
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_named_property(
    env: napi_env,
    object: napi_value,
    utf8name: *const c_char,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || utf8name.is_null() || result.is_null() {
        return napi_invalid_arg;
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
        return (*env).set_error(napi_generic_failure, "Failed to get property");
    }
    *result = (*env).alloc_value(rval.get());
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_has_named_property(
    env: napi_env,
    object: napi_value,
    utf8name: *const c_char,
    result: *mut bool,
) -> napi_status {
    if env.is_null() || utf8name.is_null() || result.is_null() {
        return napi_invalid_arg;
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
        return (*env).set_error(napi_generic_failure, "Failed to check property");
    }
    *result = found;
    (*env).clear_error()
}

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
        return (*env).set_error(napi_generic_failure, "Failed to set element");
    }
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_element(
    env: napi_env,
    object: napi_value,
    index: u32,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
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
        return (*env).set_error(napi_generic_failure, "Failed to get element");
    }
    *result = (*env).alloc_value(rval.get());
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_array_length(
    env: napi_env,
    value: napi_value,
    result: *mut u32,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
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

#[no_mangle]
pub unsafe extern "C" fn napi_throw(env: napi_env, error: napi_value) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let val = unwrap_val(error).unwrap_or_else(UndefinedValue);
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let err_root = val);
    JS_SetPendingException(&mut cx, err_root.handle(), jsapi::ExceptionStackBehavior::Capture);
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_throw_error(
    env: napi_env,
    code: *const c_char,
    msg: *const c_char,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
    let err_val = make_js_error(env_ref, b"Error\0", msg, code);
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let err_root = err_val);
    JS_SetPendingException(&mut cx, err_root.handle(), jsapi::ExceptionStackBehavior::Capture);
    env_ref.clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_throw_type_error(
    env: napi_env,
    code: *const c_char,
    msg: *const c_char,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &mut *env;
    let err_val = make_js_error(env_ref, b"TypeError\0", msg, code);
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let err_root = err_val);
    JS_SetPendingException(&mut cx, err_root.handle(), jsapi::ExceptionStackBehavior::Capture);
    env_ref.clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_is_exception_pending(
    env: napi_env,
    result: *mut bool,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let cx = (*env).js_cx();
    *result = JS_IsExceptionPending(&cx);
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_and_clear_last_exception(
    env: napi_env,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let mut exc = UndefinedValue());
    if JS_IsExceptionPending(&cx) {
        let _ = JS_GetPendingException(&mut cx, exc.handle_mut());
        JS_ClearPendingException(&cx);
    }
    *result = (*env).alloc_value(exc.get());
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_last_error_info(
    env: napi_env,
    result: *mut *const napi_extended_error_info,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    *result = &(*env).last_error as *const napi_extended_error_info;
    napi_ok
}

#[no_mangle]
pub unsafe extern "C" fn napi_create_reference(
    env: napi_env,
    value: napi_value,
    initial_refcount: u32,
    result: *mut napi_ref,
) -> napi_status {
    if env.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let val = match unwrap_val(value) {
        Some(v) => v,
        None => return (*env).set_error(napi_invalid_arg, "Null napi_value"),
    };
    let r = Box::new(NapiRefImpl {
        rooted: RootedTraceableBox::from_box(Heap::boxed(val)),
        refcount: initial_refcount,
    });
    *result = Box::into_raw(r);
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_delete_reference(env: napi_env, ref_ptr: napi_ref) -> napi_status {
    if env.is_null() || ref_ptr.is_null() {
        return napi_invalid_arg;
    }
    drop(Box::from_raw(ref_ptr));
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_get_reference_value(
    env: napi_env,
    ref_ptr: napi_ref,
    result: *mut napi_value,
) -> napi_status {
    if env.is_null() || ref_ptr.is_null() || result.is_null() {
        return napi_invalid_arg;
    }
    let val = (*ref_ptr).rooted.get();
    *result = (*env).alloc_value(val);
    (*env).clear_error()
}

#[no_mangle]
pub unsafe extern "C" fn napi_define_properties(
    env: napi_env,
    object: napi_value,
    property_count: usize,
    properties: *const napi_property_descriptor,
) -> napi_status {
    if env.is_null() || (property_count > 0 && properties.is_null()) {
        return napi_invalid_arg;
    }
    let obj_val = match unwrap_val(object) {
        Some(v) if v.is_object() => v.to_object(),
        _ => return (*env).set_error(napi_object_expected, "Expected object"),
    };
    let env_ref = &mut *env;
    let slice = std::slice::from_raw_parts(properties, property_count);

    for desc in slice {
        let name_cstr = if !desc.utf8name.is_null() {
            CStr::from_ptr(desc.utf8name).to_owned()
        } else if let Some(nv) = unwrap_val(desc.name) {
            if nv.is_string() {
                let cx = env_ref.js_cx();
                let s = jsstr_to_string(&cx, NonNull::new_unchecked(nv.to_string()));
                CString::new(s).unwrap_or_default()
            } else {
                return env_ref.set_error(napi_name_expected, "Expected property name");
            }
        } else {
            return env_ref.set_error(napi_name_expected, "Expected property name");
        };

        let prop_val = if desc.method.is_some() {
            let mut fn_val: napi_value = ptr::null_mut();
            let status = napi_create_function(
                env,
                name_cstr.as_ptr(),
                NAPI_AUTO_LENGTH,
                desc.method,
                desc.data,
                &mut fn_val,
            );
            if status != napi_ok {
                return status;
            }
            unwrap_val(fn_val).unwrap_or_else(UndefinedValue)
        } else if !desc.value.is_null() {
            unwrap_val(desc.value).unwrap_or_else(UndefinedValue)
        } else {
            UndefinedValue()
        };

        let raw_cx = env_ref.cx;
        let mut cx = env_ref.js_cx();
        rooted!(in(raw_cx) let obj_root = obj_val);
        rooted!(in(raw_cx) let val_root = prop_val);
        let _ = JS_SetProperty(&mut cx, obj_root.handle(), name_cstr.as_ptr(), val_root.handle());
    }
    env_ref.clear_error()
}

#[derive(Copy, Clone)]
struct SyncPtr(#[allow(dead_code)] *const ());
unsafe impl Sync for SyncPtr {}

/// Keeps all N-API symbols referenced so the linker preserves them in `.dynsym`
/// when `-Wl,--export-dynamic` is enabled.
#[used]
static NAPI_EXPORT_KEEPALIVE: [SyncPtr; 45] = [
    SyncPtr(napi_module_register as *const ()),
    SyncPtr(napi_open_handle_scope as *const ()),
    SyncPtr(napi_close_handle_scope as *const ()),
    SyncPtr(napi_open_escapable_handle_scope as *const ()),
    SyncPtr(napi_close_escapable_handle_scope as *const ()),
    SyncPtr(napi_escape_handle as *const ()),
    SyncPtr(napi_get_undefined as *const ()),
    SyncPtr(napi_get_null as *const ()),
    SyncPtr(napi_get_boolean as *const ()),
    SyncPtr(napi_get_global as *const ()),
    SyncPtr(napi_create_int32 as *const ()),
    SyncPtr(napi_create_uint32 as *const ()),
    SyncPtr(napi_create_int64 as *const ()),
    SyncPtr(napi_create_double as *const ()),
    SyncPtr(napi_create_string_utf8 as *const ()),
    SyncPtr(napi_create_object as *const ()),
    SyncPtr(napi_create_array as *const ()),
    SyncPtr(napi_create_array_with_length as *const ()),
    SyncPtr(napi_create_function as *const ()),
    SyncPtr(napi_create_error as *const ()),
    SyncPtr(napi_create_type_error as *const ()),
    SyncPtr(napi_typeof as *const ()),
    SyncPtr(napi_get_value_int32 as *const ()),
    SyncPtr(napi_get_value_uint32 as *const ()),
    SyncPtr(napi_get_value_int64 as *const ()),
    SyncPtr(napi_get_value_double as *const ()),
    SyncPtr(napi_get_value_bool as *const ()),
    SyncPtr(napi_get_value_string_utf8 as *const ()),
    SyncPtr(napi_get_cb_info as *const ()),
    SyncPtr(napi_set_named_property as *const ()),
    SyncPtr(napi_get_named_property as *const ()),
    SyncPtr(napi_has_named_property as *const ()),
    SyncPtr(napi_set_element as *const ()),
    SyncPtr(napi_get_element as *const ()),
    SyncPtr(napi_get_array_length as *const ()),
    SyncPtr(napi_throw as *const ()),
    SyncPtr(napi_throw_error as *const ()),
    SyncPtr(napi_throw_type_error as *const ()),
    SyncPtr(napi_is_exception_pending as *const ()),
    SyncPtr(napi_get_and_clear_last_exception as *const ()),
    SyncPtr(napi_get_last_error_info as *const ()),
    SyncPtr(napi_create_reference as *const ()),
    SyncPtr(napi_delete_reference as *const ()),
    SyncPtr(napi_get_reference_value as *const ()),
    SyncPtr(napi_define_properties as *const ()),
];
