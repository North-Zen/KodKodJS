//! Node-API (N-API) C ABI implementation for loading `.node` native addons via `libloading`.

#![allow(non_camel_case_types)]
#![allow(non_upper_case_globals)]

pub mod async_work;
pub mod buffers;
pub mod functions;
pub mod objects;
pub mod refs_scopes;
pub mod tsfn;
pub mod values;

pub use async_work::*;
pub use async_work::{has_async_work_for_cx, poll_async_work};
pub use buffers::*;
pub use functions::*;
pub use objects::*;
pub use refs_scopes::*;
pub use tsfn::*;
pub use values::*;

use libloading::Library;
use mozjs::context::JSContext;
use mozjs::conversions::ToJSValConvertible;
use mozjs::gc::RootedTraceableBox;
use mozjs::jsapi::{self, Heap};
use mozjs::jsval::{JSVal, ObjectValue, PrivateValue, UndefinedValue};
use mozjs::rooted;
use mozjs::rust::wrappers2::{
    Construct, CurrentGlobalOrNull, JS_ClearPendingException, JS_GetPendingException,
    JS_GetProperty, JS_IsExceptionPending, JS_NewPlainObject, JS_SetPendingException,
    JS_SetProperty,
};
use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr, CString};
use std::path::Path;
use std::ptr::{self, NonNull};
use std::rc::{Rc, Weak as RcWeak};
use std::sync::atomic::Ordering;
use std::sync::Arc;

use async_work::async_registry;
use tsfn::active_tsfns;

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
pub const napi_callback_scope_mismatch: napi_status = 14;
pub const napi_queue_full: napi_status = 15;
pub const napi_closing: napi_status = 16;
pub const napi_bigint_expected: napi_status = 17;
pub const napi_date_expected: napi_status = 18;
pub const napi_arraybuffer_expected: napi_status = 19;
pub const napi_detachable_arraybuffer_expected: napi_status = 20;
pub const napi_would_deadlock: napi_status = 21;
pub const napi_no_external_buffers_allowed: napi_status = 22;
pub const napi_cannot_run_js: napi_status = 23;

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
pub const napi_static: napi_property_attributes = 1 << 10;
pub const napi_default_method: napi_property_attributes = napi_writable | napi_configurable;
pub const napi_default_jsproperty: napi_property_attributes =
    napi_writable | napi_enumerable | napi_configurable;

pub type napi_typedarray_type = c_int;
pub const napi_int8_array: napi_typedarray_type = 0;
pub const napi_uint8_array: napi_typedarray_type = 1;
pub const napi_uint8_clamped_array: napi_typedarray_type = 2;
pub const napi_int16_array: napi_typedarray_type = 3;
pub const napi_uint16_array: napi_typedarray_type = 4;
pub const napi_int32_array: napi_typedarray_type = 5;
pub const napi_uint32_array: napi_typedarray_type = 6;
pub const napi_float32_array: napi_typedarray_type = 7;
pub const napi_float64_array: napi_typedarray_type = 8;
pub const napi_bigint64_array: napi_typedarray_type = 9;
pub const napi_biguint64_array: napi_typedarray_type = 10;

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
pub type napi_deferred = *mut NapiDeferredImpl;
pub type napi_async_work = *mut NapiAsyncWorkImpl;
pub type napi_threadsafe_function = *mut NapiThreadsafeFunctionImpl;

pub type napi_threadsafe_function_release_mode = c_int;
pub const napi_tsfn_release: napi_threadsafe_function_release_mode = 0;
pub const napi_tsfn_abort: napi_threadsafe_function_release_mode = 1;

pub type napi_threadsafe_function_call_mode = c_int;
pub const napi_tsfn_nonblocking: napi_threadsafe_function_call_mode = 0;
pub const napi_tsfn_blocking: napi_threadsafe_function_call_mode = 1;

pub type napi_callback =
    Option<unsafe extern "C" fn(env: napi_env, info: napi_callback_info) -> napi_value>;
pub type napi_addon_register_func =
    Option<unsafe extern "C" fn(env: napi_env, exports: napi_value) -> napi_value>;
pub type napi_finalize = Option<
    unsafe extern "C" fn(env: napi_env, finalize_data: *mut c_void, finalize_hint: *mut c_void),
>;
pub type napi_async_execute_callback =
    Option<unsafe extern "C" fn(env: napi_env, data: *mut c_void)>;
pub type napi_async_complete_callback =
    Option<unsafe extern "C" fn(env: napi_env, status: napi_status, data: *mut c_void)>;
pub type napi_threadsafe_function_call_js = Option<
    unsafe extern "C" fn(
        env: napi_env,
        js_callback: napi_value,
        context: *mut c_void,
        data: *mut c_void,
    ),
>;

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

pub(crate) struct WeakRefBox {
    pub(crate) obj: UnsafeCell<Heap<*mut jsapi::JSObject>>,
}

struct WeakRefRegistry {
    slots: Vec<RcWeak<WeakRefBox>>,
    registered: bool,
}

impl WeakRefRegistry {
    fn new() -> Self {
        Self {
            slots: Vec::new(),
            registered: false,
        }
    }
}

/// # Safety
/// Invoked by SpiderMonkey GC during weak pointer tracing with a valid `JSTracer` and the
/// boxed `WeakRefRegistry` registered on `NapiEnvImpl` (removed on `NapiEnvImpl::drop`).
unsafe extern "C" fn napi_weak_pointer_zones_cb(trc: *mut jsapi::JSTracer, data: *mut c_void) {
    if data.is_null() || trc.is_null() {
        return;
    }
    let registry = &mut *(data as *mut WeakRefRegistry);
    registry.slots.retain(|weak| {
        let Some(rc) = weak.upgrade() else {
            return false;
        };
        let heap_ptr = rc.obj.get();
        if !(*heap_ptr).get().is_null() {
            let _ = jsapi::JS_UpdateWeakPointerAfterGC(trc, heap_ptr);
        }
        true
    });
}

pub struct NapiRefImpl {
    pub(crate) refcount: u32,
    pub(crate) strong: Option<RootedTraceableBox<Heap<JSVal>>>,
    pub(crate) weak: Option<Rc<WeakRefBox>>,
    pub(crate) primitive_fallback: Option<JSVal>,
}

pub struct NapiCallbackInfoImpl {
    pub(crate) argc: usize,
    pub(crate) argv: Vec<napi_value>,
    pub(crate) this_arg: napi_value,
    pub(crate) new_target: napi_value,
    pub(crate) data: *mut c_void,
}

pub struct NapiDeferredImpl {
    pub(crate) promise: RootedTraceableBox<Heap<*mut jsapi::JSObject>>,
}

pub(crate) struct NapiWrapRecord {
    pub(crate) wrap_id: u64,
    pub(crate) native_object: *mut c_void,
    pub(crate) finalize_cb: napi_finalize,
    pub(crate) finalize_hint: *mut c_void,
    pub(crate) env_ptr: napi_env,
    pub(crate) env_alive: Rc<Cell<bool>>,
    pub(crate) finalized: Cell<bool>,
}

/// # Safety
/// Invoked as a SpiderMonkey foreground GC finalizer (`JSCLASS_FOREGROUND_FINALIZE`) for wrap
/// sentinel objects; reserved slot 0 holds a leaked `Rc<NapiWrapRecord>` created by `set_wrap_record`.
unsafe extern "C" fn napi_wrap_sentinel_finalize(
    _gcx: *mut jsapi::JS::GCContext,
    sentinel: *mut jsapi::JSObject,
) {
    if sentinel.is_null() {
        return;
    }
    let mut slot_val = UndefinedValue();
    mozjs::glue::JS_GetReservedSlot(sentinel, 0, &mut slot_val);
    if slot_val.is_undefined() {
        return;
    }
    let raw = slot_val.to_private() as *const NapiWrapRecord;
    let undef = UndefinedValue();
    jsapi::JS_SetReservedSlot(sentinel, 0, &undef);
    if raw.is_null() {
        return;
    }
    let record = Rc::from_raw(raw);
    if !record.finalized.replace(true) && record.env_alive.get() {
        if let Some(cb) = record.finalize_cb {
            cb(record.env_ptr, record.native_object, record.finalize_hint);
        }
    }
}

static NAPI_WRAP_SENTINEL_OPS: jsapi::JSClassOps = jsapi::JSClassOps {
    addProperty: None,
    delProperty: None,
    enumerate: None,
    newEnumerate: None,
    resolve: None,
    mayResolve: None,
    finalize: Some(napi_wrap_sentinel_finalize),
    call: None,
    construct: None,
    trace: None,
};

static NAPI_WRAP_SENTINEL_CLASS: jsapi::JSClass = jsapi::JSClass {
    name: c"NapiWrapSentinel".as_ptr(),
    flags: (1 << jsapi::JSCLASS_RESERVED_SLOTS_SHIFT) | jsapi::JSCLASS_FOREGROUND_FINALIZE,
    cOps: &NAPI_WRAP_SENTINEL_OPS,
    spec: ptr::null(),
    ext: ptr::null(),
    oOps: ptr::null(),
};

#[derive(Copy, Clone)]
pub(crate) struct SendPtr<T>(pub(crate) *mut T);
// SAFETY: Used solely to pass opaque N-API handle/context pointers across threads; points to
// objects synchronized on the owning JS thread or protected by an external mutex.
unsafe impl<T> Send for SendPtr<T> {}

struct NapiScope {
    // Heap-boxed individually so raw `napi_value` pointers remain stable across Vec reallocations.
    #[allow(clippy::vec_box)]
    values: Vec<Box<NapiValueBox>>,
    escapable: bool,
    escaped: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct NapiCallbackEntry {
    pub(crate) env: napi_env,
    pub(crate) cb: unsafe extern "C" fn(napi_env, napi_callback_info) -> napi_value,
    pub(crate) data: *mut c_void,
}

pub struct NapiEnvImpl {
    pub(crate) cx: *mut jsapi::JSContext,
    scopes: RefCell<Vec<NapiScope>>,
    // Holds escaped handles when an escapable scope has no enclosing parent scope.
    #[allow(clippy::vec_box)]
    root_escaped: RefCell<Vec<Box<NapiValueBox>>>,
    pub(crate) last_error: UnsafeCell<napi_extended_error_info>,
    last_error_msg: RefCell<CString>,
    callbacks: RefCell<HashMap<u32, NapiCallbackEntry>>,
    next_cb_id: Cell<u32>,
    pub(crate) wraps: RefCell<HashMap<u64, Rc<NapiWrapRecord>>>,
    pub(crate) next_wrap_id: Cell<u64>,
    // Internal WeakMap (never exposed to JS) mapping wrapped JSObjects -> sentinel GC object
    wrap_map: RefCell<Option<RootedTraceableBox<Heap<*mut jsapi::JSObject>>>>,
    weak_registry: UnsafeCell<Box<WeakRefRegistry>>,
    pub(crate) env_alive: Rc<Cell<bool>>,
}

impl Drop for NapiEnvImpl {
    fn drop(&mut self) {
        let self_ptr = self as *mut NapiEnvImpl;
        let records: Vec<Rc<NapiWrapRecord>> =
            self.wraps.get_mut().drain().map(|(_, v)| v).collect();
        for rec in records {
            if !rec.finalized.replace(true) {
                if let Some(cb) = rec.finalize_cb {
                    // SAFETY: Invokes registered C finalizer while `self_ptr` and `rec.native_object`
                    // remain valid during `NapiEnvImpl` teardown.
                    unsafe {
                        cb(self_ptr, rec.native_object, rec.finalize_hint);
                    }
                }
            }
        }
        self.env_alive.set(false);
        let cx_id = self.cx as usize;
        {
            let mut reg = async_registry().lock().unwrap();
            reg.in_flight_by_cx.remove(&cx_id);
            reg.completed.retain(|(_, item_cx_id)| *item_cx_id != cx_id);
        }
        let orphaned_tsfns: Vec<Arc<NapiThreadsafeFunctionImpl>> = {
            let mut list = active_tsfns().lock().unwrap();
            let mut owned = Vec::new();
            let mut i = 0;
            while i < list.len() {
                if list[i].cx_id == cx_id {
                    owned.push(list.swap_remove(i));
                } else {
                    i += 1;
                }
            }
            owned
        };
        for tsfn in orphaned_tsfns {
            tsfn.is_refed.store(false, Ordering::SeqCst);
            let mut guard = tsfn.state.lock().unwrap();
            guard.closing = true;
            guard.queue.clear();
            guard.finalized = true;
            tsfn.condvar.notify_all();
        }
        if self.weak_registry.get_mut().registered {
            // SAFETY: Unregisters the weak pointer zone callback before dropping `weak_registry`.
            unsafe {
                jsapi::JS_RemoveWeakPointerZonesCallback(self.cx, Some(napi_weak_pointer_zones_cb));
            }
            self.weak_registry.get_mut().registered = false;
        }
    }
}

impl NapiEnvImpl {
    fn new(cx: *mut jsapi::JSContext) -> Self {
        Self {
            cx,
            scopes: RefCell::new(Vec::new()),
            root_escaped: RefCell::new(Vec::new()),
            last_error: UnsafeCell::new(napi_extended_error_info {
                error_message: ptr::null(),
                engine_reserved: ptr::null_mut(),
                engine_error_code: 0,
                error_code: napi_ok,
            }),
            last_error_msg: RefCell::new(CString::new("").unwrap()),
            callbacks: RefCell::new(HashMap::new()),
            next_cb_id: Cell::new(1),
            wraps: RefCell::new(HashMap::new()),
            next_wrap_id: Cell::new(1),
            wrap_map: RefCell::new(None),
            weak_registry: UnsafeCell::new(Box::new(WeakRefRegistry::new())),
            env_alive: Rc::new(Cell::new(true)),
        }
    }

    /// # Safety
    /// Must be called on the active JS thread with a non-null `JSObject` belonging to `self.cx`.
    pub(crate) unsafe fn register_weak_object(&self, obj: *mut jsapi::JSObject) -> Rc<WeakRefBox> {
        let reg = &mut **self.weak_registry.get();
        if !reg.registered {
            let reg_ptr = (reg as *mut WeakRefRegistry).cast::<c_void>();
            if jsapi::JS_AddWeakPointerZonesCallback(
                self.cx,
                Some(napi_weak_pointer_zones_cb),
                reg_ptr,
            ) {
                reg.registered = true;
            }
        }
        let slot = Rc::new(WeakRefBox {
            obj: UnsafeCell::new(Heap::default()),
        });
        (*slot.obj.get()).set(obj);
        reg.slots.push(Rc::downgrade(&slot));
        slot
    }

    /// # Safety
    /// Must be called on the active JS thread while `self.cx` is inside a valid realm.
    unsafe fn ensure_wrap_map(&self) -> Result<*mut jsapi::JSObject, napi_status> {
        if let Some(ref wm) = *self.wrap_map.borrow() {
            return Ok(wm.get());
        }
        let wm = jsapi::JS::NewWeakMapObject(self.cx);
        if wm.is_null() {
            return Err(self.set_error(napi_generic_failure, "Failed to create wrap WeakMap"));
        }
        *self.wrap_map.borrow_mut() = Some(RootedTraceableBox::from_box(Heap::boxed(wm)));
        Ok(wm)
    }

    /// # Safety
    /// Must be called on the active JS thread with a valid `JSObject` pointer.
    pub(crate) unsafe fn get_wrap_id(
        &self,
        obj: *mut jsapi::JSObject,
    ) -> Result<Option<u64>, napi_status> {
        let Some(wm_ptr) = self.wrap_map.borrow().as_ref().map(|w| w.get()) else {
            return Ok(None);
        };
        let raw_cx = self.cx;
        let mut cx = self.js_cx();
        rooted!(in(raw_cx) let wm_root = wm_ptr);
        let mut realm = mozjs::realm::AutoRealm::new_from_handle(&mut cx, wm_root.handle());
        rooted!(in(raw_cx) let mut key_obj = obj);
        if !mozjs::rust::wrappers2::JS_WrapObject(&mut realm, key_obj.handle_mut()) {
            return Err(self.set_error(napi_generic_failure, "Failed to wrap object for WeakMap"));
        }
        rooted!(in(raw_cx) let key_val = ObjectValue(key_obj.get()));
        rooted!(in(raw_cx) let mut out_val = UndefinedValue());
        if !jsapi::JS::GetWeakMapEntry(
            realm.raw_cx(),
            wm_root.handle().into(),
            key_val.handle().into(),
            out_val.handle_mut().into(),
        ) {
            return Err(self.set_error(napi_generic_failure, "Failed to query wrap WeakMap"));
        }
        if out_val.get().is_object() {
            let sentinel = out_val.get().to_object();
            let mut slot_val = UndefinedValue();
            mozjs::glue::JS_GetReservedSlot(sentinel, 0, &mut slot_val);
            if !slot_val.is_undefined() {
                let raw = slot_val.to_private() as *const NapiWrapRecord;
                if !raw.is_null() {
                    let rec = &*raw;
                    if !rec.finalized.get() {
                        return Ok(Some(rec.wrap_id));
                    }
                }
            }
        }
        Ok(None)
    }

    /// # Safety
    /// Must be called on the active JS thread with a valid `JSObject` pointer.
    pub(crate) unsafe fn set_wrap_record(
        &self,
        obj: *mut jsapi::JSObject,
        record: Option<Rc<NapiWrapRecord>>,
    ) -> Result<(), napi_status> {
        let wm_ptr = self.ensure_wrap_map()?;
        let raw_cx = self.cx;
        let mut cx = self.js_cx();
        rooted!(in(raw_cx) let wm_root = wm_ptr);
        let mut realm = mozjs::realm::AutoRealm::new_from_handle(&mut cx, wm_root.handle());
        rooted!(in(raw_cx) let mut key_obj = obj);
        if !mozjs::rust::wrappers2::JS_WrapObject(&mut realm, key_obj.handle_mut()) {
            return Err(self.set_error(napi_generic_failure, "Failed to wrap object for WeakMap"));
        }
        rooted!(in(raw_cx) let key_val = ObjectValue(key_obj.get()));
        rooted!(in(raw_cx) let mut val = UndefinedValue());
        if let Some(ref rec) = record {
            let sentinel = jsapi::JS_NewObject(realm.raw_cx(), &NAPI_WRAP_SENTINEL_CLASS);
            if sentinel.is_null() {
                return Err(
                    self.set_error(napi_generic_failure, "Failed to allocate wrap sentinel")
                );
            }
            let raw_rec = Rc::into_raw(Rc::clone(rec)) as *const c_void;
            let slot_val = PrivateValue(raw_rec);
            jsapi::JS_SetReservedSlot(sentinel, 0, &slot_val);
            val.set(ObjectValue(sentinel));
        }
        if !jsapi::JS::SetWeakMapEntry(
            realm.raw_cx(),
            wm_root.handle().into(),
            key_val.handle().into(),
            val.handle().into(),
        ) {
            if let Some(ref rec) = record {
                rec.finalized.set(true);
            }
            return Err(self.set_error(napi_generic_failure, "Failed to update wrap WeakMap"));
        }
        Ok(())
    }

    pub(crate) fn set_error(&self, code: napi_status, msg: &str) -> napi_status {
        let cstr = CString::new(msg).unwrap_or_else(|_| CString::new("N-API error").unwrap());
        let ptr = cstr.as_ptr();
        *self.last_error_msg.borrow_mut() = cstr;
        // SAFETY: `NapiEnvImpl` methods execute solely on the single owning JS thread,
        // so mutating `last_error` briefly here never aliases an active `&mut`.
        unsafe {
            let err = &mut *self.last_error.get();
            err.error_message = ptr;
            err.error_code = code;
        }
        code
    }

    pub(crate) fn clear_error(&self) -> napi_status {
        // SAFETY: Executed solely on the single owning JS thread without overlapping borrows.
        unsafe {
            let err = &mut *self.last_error.get();
            err.error_message = ptr::null();
            err.error_code = napi_ok;
        }
        napi_ok
    }

    pub(crate) fn register_callback(&self, entry: NapiCallbackEntry) -> u32 {
        let cb_id = self.next_cb_id.get();
        self.next_cb_id.set(cb_id.wrapping_add(1));
        self.callbacks.borrow_mut().insert(cb_id, entry);
        cb_id
    }

    pub(crate) fn get_callback(&self, cb_id: u32) -> Option<NapiCallbackEntry> {
        self.callbacks.borrow().get(&cb_id).copied()
    }

    pub(crate) fn push_scope(&self, escapable: bool) -> *mut c_void {
        let mut scopes = self.scopes.borrow_mut();
        scopes.push(NapiScope {
            values: Vec::new(),
            escapable,
            escaped: false,
        });
        scopes.len() as *mut c_void
    }

    pub(crate) fn pop_scope(&self, scope: *mut c_void) -> napi_status {
        let expected_len = scope as usize;
        let mismatch = {
            let mut scopes = self.scopes.borrow_mut();
            if expected_len == 0 || scopes.len() != expected_len {
                true
            } else {
                scopes.pop();
                false
            }
        };
        if mismatch {
            return self.set_error(napi_handle_scope_mismatch, "Handle scope mismatch");
        }
        napi_ok
    }

    /// # Safety
    /// Must be called on the active JS thread while `self.cx` is valid.
    pub(crate) unsafe fn alloc_value(&self, val: JSVal) -> napi_value {
        let boxed = Box::new(NapiValueBox {
            rooted: RootedTraceableBox::from_box(Heap::boxed(val)),
        });
        let raw = &*boxed as *const NapiValueBox as *mut NapiValueBox;
        let mut scopes = self.scopes.borrow_mut();
        if let Some(top) = scopes.last_mut() {
            top.values.push(boxed);
        } else {
            scopes.push(NapiScope {
                values: vec![boxed],
                escapable: false,
                escaped: false,
            });
        }
        raw
    }

    /// # Safety
    /// `escapee` must be a non-null `napi_value` allocated in `self.cx` and still alive in `scope`.
    pub(crate) unsafe fn escape_handle(
        &self,
        scope: napi_escapable_handle_scope,
        escapee: napi_value,
    ) -> Result<napi_value, napi_status> {
        let idx = scope as usize;
        let mut scopes = self.scopes.borrow_mut();
        if idx == 0 || idx > scopes.len() {
            drop(scopes);
            return Err(self.set_error(napi_handle_scope_mismatch, "Escapable scope mismatch"));
        }
        let s = &mut scopes[idx - 1];
        if !s.escapable {
            drop(scopes);
            return Err(self.set_error(napi_handle_scope_mismatch, "Scope is not escapable"));
        }
        if s.escaped {
            drop(scopes);
            return Err(self.set_error(napi_escape_called_twice, "napi_escape_handle called twice"));
        }
        s.escaped = true;
        let val = (*escapee).rooted.get();
        let boxed = Box::new(NapiValueBox {
            rooted: RootedTraceableBox::from_box(Heap::boxed(val)),
        });
        let raw = &*boxed as *const NapiValueBox as *mut NapiValueBox;
        if idx >= 2 {
            scopes[idx - 2].values.push(boxed);
        } else {
            self.root_escaped.borrow_mut().push(boxed);
        }
        Ok(raw)
    }

    /// # Safety
    /// `self.cx` must be non-null and invoked exclusively on the owning JS thread.
    pub(crate) unsafe fn js_cx(&self) -> JSContext {
        JSContext::from_ptr(NonNull::new_unchecked(self.cx))
    }

    /// # Safety
    /// `self.cx` must be non-null and invoked exclusively on the owning JS thread.
    pub(crate) unsafe fn check_pending_exception(&self) -> Result<(), napi_status> {
        let cx = self.js_cx();
        if JS_IsExceptionPending(&cx) {
            return Err(self.set_error(napi_pending_exception, "Exception is pending"));
        }
        Ok(())
    }
}

macro_rules! check_args {
    ($env:expr $(, $cond:expr)+ $(,)?) => {
        if $env.is_null() {
            return crate::napi::napi_invalid_arg;
        }
        $(
            if $cond {
                return (*$env).set_error(crate::napi::napi_invalid_arg, "Invalid argument");
            }
        )+
    };
}
pub(crate) use check_args;

thread_local! {
    static NAPI_ENVS: RefCell<HashMap<usize, *mut NapiEnvImpl>> = RefCell::new(HashMap::new());
    static LAST_REGISTERED_MODULE: RefCell<Option<*const napi_module>> = const { RefCell::new(None) };
    static LOADED_LIBRARIES: RefCell<Vec<Library>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn get_or_create_env(cx: *mut jsapi::JSContext) -> napi_env {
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

/// # Safety
/// `v` must be null or a valid live `napi_value` box from the active `NapiEnvImpl`.
pub(crate) unsafe fn unwrap_val(v: napi_value) -> Option<JSVal> {
    if v.is_null() {
        None
    } else {
        Some((*v).rooted.get())
    }
}

/// # Safety
/// `env` must be active on the JS thread; `msg` and `code` must be null or valid NUL-terminated C strings.
pub(crate) unsafe fn make_js_error(
    env: &NapiEnvImpl,
    ctor_name: &[u8],
    msg: *const c_char,
    code: *const c_char,
) -> JSVal {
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
        let _ = Construct(
            &mut cx,
            ctor_val.handle(),
            new_target.handle(),
            &args,
            err_obj.handle_mut(),
        );
    }
    if err_obj.get().is_null() {
        err_obj.set(JS_NewPlainObject(&mut cx));
        let _ = JS_SetProperty(
            &mut cx,
            err_obj.handle(),
            c"message".as_ptr(),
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
            c"code".as_ptr(),
            code_val.handle(),
        );
    }
    ObjectValue(err_obj.get())
}

// ============================================================================
// Native `dlopen` Entrypoint for KodKodJS
// ============================================================================

/// Load a `.node` N-API shared library and initialize it against `exports_obj`.
/// # Safety
/// Caller must pass valid SpiderMonkey context and JS object pointers on the active JS thread.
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

    let register_fn: unsafe extern "C" fn(napi_env, napi_value) -> napi_value = if let Some(
        mod_ptr,
    ) =
        registered_mod
    {
        if mod_ptr.is_null() {
            return Err(format!(
                "Addon '{}' registered a null napi_module",
                filename
            ));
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
    let env = &*env_ptr;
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
// Core Module, Error, and Exception N-API Exports
// ============================================================================

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_module_register(mod_ptr: *const napi_module) {
    LAST_REGISTERED_MODULE.with(|slot| {
        *slot.borrow_mut() = Some(mod_ptr);
    });
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_version(env: napi_env, result: *mut u32) -> napi_status {
    check_args!(env, result.is_null());
    *result = 8;
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_last_error_info(
    env: napi_env,
    result: *mut *const napi_extended_error_info,
) -> napi_status {
    check_args!(env, result.is_null());
    *result = (*env).last_error.get();
    napi_ok
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_throw(env: napi_env, error: napi_value) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let val = unwrap_val(error).unwrap_or_else(UndefinedValue);
    let raw_cx = (*env).cx;
    let mut cx = (*env).js_cx();
    rooted!(in(raw_cx) let err_root = val);
    JS_SetPendingException(
        &mut cx,
        err_root.handle(),
        jsapi::ExceptionStackBehavior::Capture,
    );
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_throw_error(
    env: napi_env,
    code: *const c_char,
    msg: *const c_char,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let err_val = make_js_error(env_ref, b"Error\0", msg, code);
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let err_root = err_val);
    JS_SetPendingException(
        &mut cx,
        err_root.handle(),
        jsapi::ExceptionStackBehavior::Capture,
    );
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_throw_type_error(
    env: napi_env,
    code: *const c_char,
    msg: *const c_char,
) -> napi_status {
    if env.is_null() {
        return napi_invalid_arg;
    }
    let env_ref = &*env;
    let err_val = make_js_error(env_ref, b"TypeError\0", msg, code);
    let raw_cx = env_ref.cx;
    let mut cx = env_ref.js_cx();
    rooted!(in(raw_cx) let err_root = err_val);
    JS_SetPendingException(
        &mut cx,
        err_root.handle(),
        jsapi::ExceptionStackBehavior::Capture,
    );
    env_ref.clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_is_exception_pending(
    env: napi_env,
    result: *mut bool,
) -> napi_status {
    check_args!(env, result.is_null());
    let cx = (*env).js_cx();
    *result = JS_IsExceptionPending(&cx);
    (*env).clear_error()
}

/// # Safety
/// Caller must pass a valid `napi_env` (when required) and valid, properly aligned C ABI pointers for all non-null arguments.
#[no_mangle]
pub unsafe extern "C" fn napi_get_and_clear_last_exception(
    env: napi_env,
    result: *mut napi_value,
) -> napi_status {
    check_args!(env, result.is_null());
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

#[derive(Copy, Clone)]
struct SyncPtr(#[allow(dead_code)] *const ());
// SAFETY: `NAPI_EXPORT_KEEPALIVE` only stores immutable function code pointers in static storage.
unsafe impl Sync for SyncPtr {}

include!("../napi_exports.rs");

macro_rules! define_napi_keepalive {
    ($($sym:ident),+ $(,)?) => {
        const NAPI_EXPORT_COUNT: usize = [$($sym as *const ()),+].len();

        #[cfg(test)]
        const NAPI_EXPORT_NAMES: &[&str] = &[$(stringify!($sym)),+];

        /// Keeps all N-API symbols referenced so the linker preserves them in `.dynsym`
        /// when `-Wl,--export-dynamic` is enabled.
        #[used]
        static NAPI_EXPORT_KEEPALIVE: [SyncPtr; NAPI_EXPORT_COUNT] = [
            $(SyncPtr($sym as *const ())),+
        ];
    };
}

for_each_napi_export!(define_napi_keepalive);

#[cfg(test)]
mod tests;
