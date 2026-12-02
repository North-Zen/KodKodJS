use super::async_work::async_pool_worker_count;
use super::*;
use mozjs::jsapi::{JS_NewGlobalObject, OnNewGlobalHookOption};
use mozjs::realm::AutoRealm;
use mozjs::rust::{
    evaluate_script, CompileOptionsWrapper, HandleObject, RealmOptions, Runtime as MozRuntime,
    SIMPLE_GLOBAL_CLASS,
};
use std::sync::{atomic::AtomicBool, Condvar, Mutex};

unsafe extern "C" fn test_cb_return_magic(env: napi_env, info: napi_callback_info) -> napi_value {
    let mut data: *mut c_void = ptr::null_mut();
    let _ = napi_get_cb_info(
        env,
        info,
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
        &mut data,
    );
    let mut out: napi_value = ptr::null_mut();
    let magic = data as usize as i32;
    let _ = napi_create_int32(env, magic, &mut out);
    out
}

fn run_with_napi_env<F>(f: F)
where
    F: FnOnce(napi_env, &mut JSContext, HandleObject),
{
    let engine_handle = crate::get_shared_engine_handle().expect("engine init");
    let mut moz_rt = MozRuntime::new(engine_handle);
    let cx = moz_rt.cx();
    let raw_cx = unsafe { cx.raw_cx() };
    unsafe {
        let realm_options = RealmOptions::default();
        rooted!(in(raw_cx) let global = JS_NewGlobalObject(
            raw_cx,
            &SIMPLE_GLOBAL_CLASS,
            ptr::null_mut(),
            OnNewGlobalHookOption::FireOnNewGlobalHook,
            &*realm_options,
        ));
        assert!(!global.get().is_null());
        let mut realm = AutoRealm::new_from_handle(cx, global.handle());
        let env = get_or_create_env(raw_cx);
        let mut scope: napi_handle_scope = ptr::null_mut();
        assert_eq!(napi_open_handle_scope(env, &mut scope), napi_ok);
        f(env, &mut realm, global.handle());
        assert_eq!(napi_close_handle_scope(env, scope), napi_ok);
        NAPI_ENVS.with(|envs| {
            if let Some(removed) = envs.borrow_mut().remove(&(raw_cx as usize)) {
                drop(Box::from_raw(removed));
            }
        });
    }
}

#[test]
fn wrap_id_is_not_accessible_or_spoofable_via_prototype_or_property() {
    run_with_napi_env(|env, cx, global| unsafe {
        let raw_cx = cx.raw_cx();
        let mut wrapped_val: napi_value = ptr::null_mut();
        assert_eq!(napi_create_object(env, &mut wrapped_val), napi_ok);

        let secret_ptr = 0xDEAD_BEEFusize as *mut c_void;
        assert_eq!(
            napi_wrap(
                env,
                wrapped_val,
                secret_ptr,
                None,
                ptr::null_mut(),
                ptr::null_mut()
            ),
            napi_ok
        );

        // Expose wrapped object as globalThis.wrapped
        let mut global_napi: napi_value = ptr::null_mut();
        assert_eq!(napi_get_global(env, &mut global_napi), napi_ok);
        assert_eq!(
            napi_set_named_property(env, global_napi, c"wrapped".as_ptr(), wrapped_val),
            napi_ok
        );

        // Create child = Object.create(wrapped), spoofed = { __kod_napi_wrap_id: wrapped.__kod_napi_wrap_id },
        // and try overwriting wrapped.__kod_napi_wrap_id
        let script = r#"
            globalThis.child = Object.create(globalThis.wrapped);
            globalThis.spoof = { __kod_napi_wrap_id: globalThis.wrapped.__kod_napi_wrap_id || 1 };
            globalThis.leakedProp = globalThis.wrapped.__kod_napi_wrap_id;
            try { globalThis.wrapped.__kod_napi_wrap_id = 999999; } catch (_) {}
        "#;
        rooted!(in(raw_cx) let mut rval = UndefinedValue());
        let opts = CompileOptionsWrapper::new(cx, CString::new("wrap_test.js").unwrap(), 1);
        assert!(evaluate_script(cx, global, script, rval.handle_mut(), opts).is_ok());

        // 1. Wrapped object must NOT expose __kod_napi_wrap_id to JS
        let mut leaked_prop: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_named_property(env, global_napi, c"leakedProp".as_ptr(), &mut leaked_prop),
            napi_ok
        );
        let mut leaked_type = -1;
        assert_eq!(napi_typeof(env, leaked_prop, &mut leaked_type), napi_ok);
        assert_eq!(leaked_type, napi_undefined, "wrap id leaked to JS");

        // 2. Object.create(wrapped) must NOT unwrap to parent's native pointer
        let mut child_val: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_named_property(env, global_napi, c"child".as_ptr(), &mut child_val),
            napi_ok
        );
        let mut out_ptr: *mut c_void = ptr::null_mut();
        assert_ne!(
            napi_unwrap(env, child_val, &mut out_ptr),
            napi_ok,
            "Object.create(wrapped) must not unwrap"
        );
        assert!(out_ptr.is_null());

        // 3. Spoofed object with __kod_napi_wrap_id must NOT unwrap
        let mut spoof_val: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_named_property(env, global_napi, c"spoof".as_ptr(), &mut spoof_val),
            napi_ok
        );
        assert_ne!(
            napi_unwrap(env, spoof_val, &mut out_ptr),
            napi_ok,
            "spoofed __kod_napi_wrap_id must not unwrap"
        );

        // 4. Original wrapped object must still unwrap even after JS tried overwriting __kod_napi_wrap_id
        assert_eq!(napi_unwrap(env, wrapped_val, &mut out_ptr), napi_ok);
        assert_eq!(out_ptr, secret_ptr);

        // 5. Removing wrap must clear the internal mapping
        let mut removed_ptr: *mut c_void = ptr::null_mut();
        assert_eq!(
            napi_remove_wrap(env, wrapped_val, &mut removed_ptr),
            napi_ok
        );
        assert_eq!(removed_ptr, secret_ptr);
        assert_ne!(napi_unwrap(env, wrapped_val, &mut out_ptr), napi_ok);
    });
}

#[test]
fn function_and_class_callback_ids_are_not_tamperable_from_js() {
    run_with_napi_env(|env, cx, global| unsafe {
        let raw_cx = cx.raw_cx();
        let mut fn1: napi_value = ptr::null_mut();
        let mut fn2: napi_value = ptr::null_mut();
        assert_eq!(
            napi_create_function(
                env,
                c"fn1".as_ptr(),
                3,
                Some(test_cb_return_magic),
                42usize as *mut c_void,
                &mut fn1,
            ),
            napi_ok
        );
        assert_eq!(
            napi_create_function(
                env,
                c"fn2".as_ptr(),
                3,
                Some(test_cb_return_magic),
                99usize as *mut c_void,
                &mut fn2,
            ),
            napi_ok
        );

        let mut cls: napi_value = ptr::null_mut();
        assert_eq!(
            napi_define_class(
                env,
                c"MyCls".as_ptr(),
                5,
                Some(test_cb_return_magic),
                77usize as *mut c_void,
                0,
                ptr::null(),
                &mut cls,
            ),
            napi_ok
        );

        let mut global_napi: napi_value = ptr::null_mut();
        assert_eq!(napi_get_global(env, &mut global_napi), napi_ok);
        assert_eq!(
            napi_set_named_property(env, global_napi, c"fn1".as_ptr(), fn1),
            napi_ok
        );
        assert_eq!(
            napi_set_named_property(env, global_napi, c"fn2".as_ptr(), fn2),
            napi_ok
        );
        assert_eq!(
            napi_set_named_property(env, global_napi, c"MyCls".as_ptr(), cls),
            napi_ok
        );

        let script = r#"
            globalThis.fn1Id = globalThis.fn1.__kod_napi_id;
            globalThis.clsId = globalThis.MyCls.__kod_napi_id;
            try { globalThis.fn2.__kod_napi_id = 1; } catch (_) {}
            globalThis.res1 = globalThis.fn1();
            globalThis.res2 = globalThis.fn2();
            globalThis.resCls = globalThis.MyCls();
        "#;
        rooted!(in(raw_cx) let mut rval = UndefinedValue());
        let opts = CompileOptionsWrapper::new(cx, CString::new("fn_test.js").unwrap(), 1);
        assert!(evaluate_script(cx, global, script, rval.handle_mut(), opts).is_ok());

        let mut fn1_id: napi_value = ptr::null_mut();
        let mut cls_id: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_named_property(env, global_napi, c"fn1Id".as_ptr(), &mut fn1_id),
            napi_ok
        );
        assert_eq!(
            napi_get_named_property(env, global_napi, c"clsId".as_ptr(), &mut cls_id),
            napi_ok
        );
        let mut t1 = -1;
        let mut t2 = -1;
        assert_eq!(napi_typeof(env, fn1_id, &mut t1), napi_ok);
        assert_eq!(napi_typeof(env, cls_id, &mut t2), napi_ok);
        assert_eq!(t1, napi_undefined, "fn1.__kod_napi_id must not exist");
        assert_eq!(t2, napi_undefined, "MyCls.__kod_napi_id must not exist");

        let mut res1: napi_value = ptr::null_mut();
        let mut res2: napi_value = ptr::null_mut();
        let mut res_cls: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_named_property(env, global_napi, c"res1".as_ptr(), &mut res1),
            napi_ok
        );
        assert_eq!(
            napi_get_named_property(env, global_napi, c"res2".as_ptr(), &mut res2),
            napi_ok
        );
        assert_eq!(
            napi_get_named_property(env, global_napi, c"resCls".as_ptr(), &mut res_cls),
            napi_ok
        );
        let (mut i1, mut i2, mut i3) = (0, 0, 0);
        assert_eq!(napi_get_value_int32(env, res1, &mut i1), napi_ok);
        assert_eq!(napi_get_value_int32(env, res2, &mut i2), napi_ok);
        assert_eq!(napi_get_value_int32(env, res_cls, &mut i3), napi_ok);
        assert_eq!(i1, 42);
        assert_eq!(i2, 99);
        assert_eq!(i3, 77);
    });
}

#[test]
fn wrap_finalizer_runs_on_gc_and_rejects_double_wrap() {
    use std::sync::atomic::AtomicUsize;
    static FINALIZED_CALLS: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "C" fn test_finalize(_env: napi_env, data: *mut c_void, hint: *mut c_void) {
        if data as usize == 0x1234 && hint as usize == 0x5678 {
            FINALIZED_CALLS.fetch_add(1, Ordering::SeqCst);
        }
    }

    FINALIZED_CALLS.store(0, Ordering::SeqCst);
    run_with_napi_env(|env, cx, _global| unsafe {
        let raw_cx = cx.raw_cx();
        let mut inner_scope: napi_handle_scope = ptr::null_mut();
        assert_eq!(napi_open_handle_scope(env, &mut inner_scope), napi_ok);

        let mut obj1: napi_value = ptr::null_mut();
        assert_eq!(napi_create_object(env, &mut obj1), napi_ok);
        assert_eq!(
            napi_wrap(
                env,
                obj1,
                0x1234usize as *mut c_void,
                Some(test_finalize),
                0x5678usize as *mut c_void,
                ptr::null_mut(),
            ),
            napi_ok
        );
        // Double-wrap must be rejected
        assert_ne!(
            napi_wrap(
                env,
                obj1,
                0x9999usize as *mut c_void,
                Some(test_finalize),
                ptr::null_mut(),
                ptr::null_mut(),
            ),
            napi_ok
        );

        assert_eq!(napi_close_handle_scope(env, inner_scope), napi_ok);
        jsapi::JS_GC(raw_cx, jsapi::JS::GCReason::API);
        assert_eq!(
            FINALIZED_CALLS.load(Ordering::SeqCst),
            1,
            "wrap finalizer must run when wrapped object is collected by GC"
        );
    });
}

#[test]
fn weak_ref_allows_gc_and_strong_ref_preserves_object() {
    run_with_napi_env(|env, cx, _global| unsafe {
        let raw_cx = cx.raw_cx();

        // 1. Weak ref (initial_refcount = 0) allows GC collection
        let mut weak_ref: napi_ref = ptr::null_mut();
        let mut scope1: napi_handle_scope = ptr::null_mut();
        assert_eq!(napi_open_handle_scope(env, &mut scope1), napi_ok);
        let mut obj1: napi_value = ptr::null_mut();
        assert_eq!(napi_create_object(env, &mut obj1), napi_ok);
        assert_eq!(napi_create_reference(env, obj1, 0, &mut weak_ref), napi_ok);
        assert_eq!(napi_close_handle_scope(env, scope1), napi_ok);

        jsapi::JS_GC(raw_cx, jsapi::JS::GCReason::API);
        let mut resolved1: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_reference_value(env, weak_ref, &mut resolved1),
            napi_ok
        );
        assert!(
            resolved1.is_null(),
            "weak ref should return null after object is collected"
        );
        assert_eq!(napi_delete_reference(env, weak_ref), napi_ok);

        // 2. Strong ref (refcount > 0) keeps object alive until unref -> 0
        let mut dyn_ref: napi_ref = ptr::null_mut();
        let mut scope2: napi_handle_scope = ptr::null_mut();
        assert_eq!(napi_open_handle_scope(env, &mut scope2), napi_ok);
        let mut obj2: napi_value = ptr::null_mut();
        assert_eq!(napi_create_object(env, &mut obj2), napi_ok);
        assert_eq!(napi_create_reference(env, obj2, 0, &mut dyn_ref), napi_ok);
        let mut count = 0;
        assert_eq!(napi_reference_ref(env, dyn_ref, &mut count), napi_ok);
        assert_eq!(count, 1);
        assert_eq!(napi_close_handle_scope(env, scope2), napi_ok);

        jsapi::JS_GC(raw_cx, jsapi::JS::GCReason::API);
        let mut scope3: napi_handle_scope = ptr::null_mut();
        assert_eq!(napi_open_handle_scope(env, &mut scope3), napi_ok);
        let mut resolved2: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_reference_value(env, dyn_ref, &mut resolved2),
            napi_ok
        );
        assert!(!resolved2.is_null(), "strong ref should survive GC");
        assert_eq!(napi_close_handle_scope(env, scope3), napi_ok);

        assert_eq!(napi_reference_unref(env, dyn_ref, &mut count), napi_ok);
        assert_eq!(count, 0);
        jsapi::JS_GC(raw_cx, jsapi::JS::GCReason::API);
        let mut resolved3: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_reference_value(env, dyn_ref, &mut resolved3),
            napi_ok
        );
        assert!(
            resolved3.is_null(),
            "reference unreffed to 0 must be collectible by GC"
        );
        assert_eq!(napi_delete_reference(env, dyn_ref), napi_ok);
    });
}

#[test]
fn define_properties_supports_getters_setters_and_attributes() {
    use std::sync::atomic::AtomicI32;
    static STORED_VAL: AtomicI32 = AtomicI32::new(10);

    unsafe extern "C" fn test_getter(env: napi_env, _info: napi_callback_info) -> napi_value {
        let mut out: napi_value = ptr::null_mut();
        let _ = napi_create_int32(env, STORED_VAL.load(Ordering::SeqCst), &mut out);
        out
    }
    unsafe extern "C" fn test_setter(env: napi_env, info: napi_callback_info) -> napi_value {
        let mut argc = 1usize;
        let mut arg: napi_value = ptr::null_mut();
        let _ = napi_get_cb_info(
            env,
            info,
            &mut argc,
            &mut arg,
            ptr::null_mut(),
            ptr::null_mut(),
        );
        let mut v = 0i32;
        if napi_get_value_int32(env, arg, &mut v) == napi_ok {
            STORED_VAL.store(v, Ordering::SeqCst);
        }
        let mut undef: napi_value = ptr::null_mut();
        let _ = napi_get_undefined(env, &mut undef);
        undef
    }

    STORED_VAL.store(10, Ordering::SeqCst);
    run_with_napi_env(|env, cx, global| unsafe {
        let raw_cx = cx.raw_cx();
        let mut obj: napi_value = ptr::null_mut();
        assert_eq!(napi_create_object(env, &mut obj), napi_ok);

        let mut ro_val: napi_value = ptr::null_mut();
        assert_eq!(napi_create_int32(env, 123, &mut ro_val), napi_ok);

        let descs = [
            napi_property_descriptor {
                utf8name: c"prop".as_ptr(),
                name: ptr::null_mut(),
                method: None,
                getter: Some(test_getter),
                setter: Some(test_setter),
                value: ptr::null_mut(),
                attributes: napi_enumerable | napi_configurable,
                data: ptr::null_mut(),
            },
            napi_property_descriptor {
                utf8name: c"readOnly".as_ptr(),
                name: ptr::null_mut(),
                method: None,
                getter: None,
                setter: None,
                value: ro_val,
                attributes: napi_enumerable, // not writable
                data: ptr::null_mut(),
            },
        ];
        assert_eq!(
            napi_define_properties(env, obj, descs.len(), descs.as_ptr()),
            napi_ok
        );

        let mut global_napi: napi_value = ptr::null_mut();
        assert_eq!(napi_get_global(env, &mut global_napi), napi_ok);
        assert_eq!(
            napi_set_named_property(env, global_napi, c"target".as_ptr(), obj),
            napi_ok
        );

        let script = r#"
            globalThis.before = globalThis.target.prop;
            globalThis.target.prop = 77;
            globalThis.after = globalThis.target.prop;
            globalThis.roBefore = globalThis.target.readOnly;
            globalThis.target.readOnly = 999;
            globalThis.roAfter = globalThis.target.readOnly;
            const d = Object.getOwnPropertyDescriptor(globalThis.target, 'readOnly');
            globalThis.roDesc = d ? (d.writable === false && d.enumerable === true && d.configurable === false) : false;
        "#;
        rooted!(in(raw_cx) let mut rval = UndefinedValue());
        let opts = CompileOptionsWrapper::new(cx, CString::new("props_test.js").unwrap(), 1);
        assert!(evaluate_script(cx, global, script, rval.handle_mut(), opts).is_ok());

        let check_i32 = |name: &std::ffi::CStr| -> i32 {
            let mut v: napi_value = ptr::null_mut();
            assert_eq!(
                napi_get_named_property(env, global_napi, name.as_ptr(), &mut v),
                napi_ok
            );
            let mut out = 0i32;
            assert_eq!(napi_get_value_int32(env, v, &mut out), napi_ok);
            out
        };
        assert_eq!(check_i32(c"before"), 10);
        assert_eq!(check_i32(c"after"), 77);
        assert_eq!(check_i32(c"roBefore"), 123);
        assert_eq!(check_i32(c"roAfter"), 123);

        let mut desc_ok: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_named_property(env, global_napi, c"roDesc".as_ptr(), &mut desc_ok),
            napi_ok
        );
        let mut b = false;
        assert_eq!(napi_get_value_bool(env, desc_ok, &mut b), napi_ok);
        assert!(
            b,
            "expected non-writable, enumerable, non-configurable descriptor"
        );
    });
}

#[test]
fn escapable_scope_from_outermost_scope_is_not_dangling_and_survives_gc() {
    let engine_handle = crate::get_shared_engine_handle().expect("engine init");
    let mut moz_rt = MozRuntime::new(engine_handle);
    let cx = moz_rt.cx();
    let raw_cx = unsafe { cx.raw_cx() };
    unsafe {
        let realm_options = RealmOptions::default();
        rooted!(in(raw_cx) let global = JS_NewGlobalObject(
            raw_cx,
            &SIMPLE_GLOBAL_CLASS,
            ptr::null_mut(),
            OnNewGlobalHookOption::FireOnNewGlobalHook,
            &*realm_options,
        ));
        let _realm = AutoRealm::new_from_handle(cx, global.handle());
        let env = get_or_create_env(raw_cx);

        // Outermost scope (idx == 1): no enclosing parent scope exists.
        let mut scope: napi_escapable_handle_scope = ptr::null_mut();
        assert_eq!(napi_open_escapable_handle_scope(env, &mut scope), napi_ok);

        let mut inner_str: napi_value = ptr::null_mut();
        assert_eq!(
            napi_create_string_utf8(
                env,
                c"outer_escape_ok".as_ptr(),
                NAPI_AUTO_LENGTH,
                &mut inner_str
            ),
            napi_ok
        );
        let mut escaped: napi_value = ptr::null_mut();
        assert_eq!(
            napi_escape_handle(env, scope, inner_str, &mut escaped),
            napi_ok
        );

        // Escaping twice must fail with napi_escape_called_twice.
        let mut escaped_twice: napi_value = ptr::null_mut();
        assert_eq!(
            napi_escape_handle(env, scope, inner_str, &mut escaped_twice),
            napi_escape_called_twice
        );

        assert_eq!(napi_close_escapable_handle_scope(env, scope), napi_ok);
        jsapi::JS_GC(raw_cx, jsapi::JS::GCReason::API);

        let mut buf = [0u8; 64];
        let mut written = 0usize;
        assert_eq!(
            napi_get_value_string_utf8(
                env,
                escaped,
                buf.as_mut_ptr() as *mut c_char,
                buf.len(),
                &mut written
            ),
            napi_ok
        );
        assert_eq!(&buf[..written], b"outer_escape_ok");

        NAPI_ENVS.with(|envs| {
            if let Some(removed) = envs.borrow_mut().remove(&(raw_cx as usize)) {
                drop(Box::from_raw(removed));
            }
        });
    }
}

#[test]
fn small_inline_typedarray_pointer_remains_valid_across_gc() {
    run_with_napi_env(|env, cx, global| unsafe {
        let raw_cx = cx.raw_cx();
        let mut global_napi: napi_value = ptr::null_mut();
        assert_eq!(napi_get_global(env, &mut global_napi), napi_ok);

        // Small Uint8Array (4 bytes) starts inline inside SpiderMonkey's nursery JSObject.
        let script = "globalThis.__smallTa = new Uint8Array([11, 22, 33, 44]);";
        rooted!(in(raw_cx) let mut rval = UndefinedValue());
        let opts = CompileOptionsWrapper::new(cx, CString::new("inline_ta.js").unwrap(), 1);
        assert!(evaluate_script(cx, global, script, rval.handle_mut(), opts).is_ok());

        let mut ta_val: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_named_property(env, global_napi, c"__smallTa".as_ptr(), &mut ta_val),
            napi_ok
        );

        let mut ptr_before: *mut c_void = ptr::null_mut();
        let mut len_before = 0usize;
        assert_eq!(
            napi_get_typedarray_info(
                env,
                ta_val,
                ptr::null_mut(),
                &mut len_before,
                &mut ptr_before,
                ptr::null_mut(),
                ptr::null_mut()
            ),
            napi_ok
        );
        assert_eq!(len_before, 4);
        assert!(!ptr_before.is_null());

        // Force minor/major GC so nursery JSObject promotes to tenured heap.
        jsapi::JS_GC(raw_cx, jsapi::JS::GCReason::API);

        let mut ptr_after: *mut c_void = ptr::null_mut();
        assert_eq!(
            napi_get_typedarray_info(
                env,
                ta_val,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut ptr_after,
                ptr::null_mut(),
                ptr::null_mut()
            ),
            napi_ok
        );
        assert_eq!(
            ptr_before, ptr_after,
            "out-of-line data pointer must remain stable even when GC moves JSObject"
        );
        let bytes = std::slice::from_raw_parts(ptr_before as *const u8, 4);
        assert_eq!(bytes, &[11, 22, 33, 44]);
    });
}

#[test]
fn tsfn_per_instance_queue_blocking_and_abort_cleanup() {
    use std::sync::atomic::AtomicUsize;
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    static FINALIZED: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn count_call_js(
        _env: napi_env,
        _js_cb: napi_value,
        _ctx: *mut c_void,
        _data: *mut c_void,
    ) {
        CALLS.fetch_add(1, Ordering::SeqCst);
    }
    unsafe extern "C" fn count_finalize(_env: napi_env, _data: *mut c_void, _hint: *mut c_void) {
        FINALIZED.fetch_add(1, Ordering::SeqCst);
    }

    CALLS.store(0, Ordering::SeqCst);
    FINALIZED.store(0, Ordering::SeqCst);

    run_with_napi_env(|env, cx, _global| unsafe {
        let raw_cx = cx.raw_cx();
        let mut fn_val: napi_value = ptr::null_mut();
        assert_eq!(
            napi_create_function(
                env,
                c"noop".as_ptr(),
                4,
                Some(test_cb_return_magic),
                ptr::null_mut(),
                &mut fn_val
            ),
            napi_ok
        );

        // Two independent TSFNs: max_queue_size=1 on tsfn1 must not affect tsfn2.
        let mut tsfn1: napi_threadsafe_function = ptr::null_mut();
        let mut tsfn2: napi_threadsafe_function = ptr::null_mut();
        assert_eq!(
            napi_create_threadsafe_function(
                env,
                fn_val,
                ptr::null_mut(),
                ptr::null_mut(),
                1,
                2,
                ptr::null_mut(),
                Some(count_finalize),
                ptr::null_mut(),
                Some(count_call_js),
                &mut tsfn1,
            ),
            napi_ok
        );
        assert_eq!(
            napi_create_threadsafe_function(
                env,
                fn_val,
                ptr::null_mut(),
                ptr::null_mut(),
                1,
                1,
                ptr::null_mut(),
                Some(count_finalize),
                ptr::null_mut(),
                Some(count_call_js),
                &mut tsfn2,
            ),
            napi_ok
        );

        assert_eq!(
            napi_call_threadsafe_function(tsfn1, ptr::null_mut(), napi_tsfn_nonblocking),
            napi_ok
        );
        assert_eq!(
            napi_call_threadsafe_function(tsfn1, ptr::null_mut(), napi_tsfn_nonblocking),
            napi_queue_full
        );
        assert_eq!(
            napi_call_threadsafe_function(tsfn2, ptr::null_mut(), napi_tsfn_nonblocking),
            napi_ok
        );

        // Aborting tsfn1 clears its queued item and wakes up blocking callers with napi_closing.
        let tsfn1_addr = tsfn1 as usize;
        let handle = std::thread::spawn(move || {
            let ptr = tsfn1_addr as napi_threadsafe_function;
            napi_call_threadsafe_function(ptr, ptr::null_mut(), napi_tsfn_blocking)
        });
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(
            napi_release_threadsafe_function(tsfn1, napi_tsfn_abort),
            napi_ok
        );
        assert_eq!(handle.join().unwrap(), napi_closing);
        assert_eq!(
            napi_release_threadsafe_function(tsfn1, napi_tsfn_release),
            napi_ok
        );

        // Releasing tsfn2 normally drains its queued item, then finalizes.
        assert_eq!(
            napi_release_threadsafe_function(tsfn2, napi_tsfn_release),
            napi_ok
        );
        let _ = poll_async_work(raw_cx);

        // Only tsfn2's call ran (tsfn1's queue was cleared on abort); both finalized cleanly.
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(FINALIZED.load(Ordering::SeqCst), 2);
        assert!(!has_async_work_for_cx(raw_cx));
    });
}

#[test]
fn async_work_bounded_pool_cancel_and_delete_before_complete() {
    struct SharedGate {
        state: Mutex<(bool, usize)>,
        cv: Condvar,
        ran_cancelled_exec: AtomicBool,
        results: Mutex<Vec<(usize, napi_status)>>,
    }
    struct JobCtx {
        id: usize,
        gate: Arc<SharedGate>,
        is_cancel_target: bool,
    }

    unsafe extern "C" fn exec_cb(_env: napi_env, data: *mut c_void) {
        let ctx = &*(data as *const JobCtx);
        if ctx.is_cancel_target {
            ctx.gate.ran_cancelled_exec.store(true, Ordering::SeqCst);
            return;
        }
        let mut lock = ctx.gate.state.lock().unwrap();
        lock.1 += 1;
        ctx.gate.cv.notify_all();
        while !lock.0 {
            lock = ctx.gate.cv.wait(lock).unwrap();
        }
    }

    unsafe extern "C" fn complete_cb(_env: napi_env, status: napi_status, data: *mut c_void) {
        let ctx = &*(data as *const JobCtx);
        ctx.gate.results.lock().unwrap().push((ctx.id, status));
    }

    run_with_napi_env(|env, cx, _global| unsafe {
        let raw_cx = cx.raw_cx();
        let pool_size = async_pool_worker_count();
        assert!(pool_size >= 2);

        let gate = Arc::new(SharedGate {
            state: Mutex::new((false, 0)),
            cv: Condvar::new(),
            ran_cancelled_exec: AtomicBool::new(false),
            results: Mutex::new(Vec::new()),
        });

        let mut job_boxes: Vec<Box<JobCtx>> = Vec::new();
        let mut works: Vec<napi_async_work> = Vec::new();
        for id in 0..pool_size {
            let mut job = Box::new(JobCtx {
                id,
                gate: Arc::clone(&gate),
                is_cancel_target: false,
            });
            let data_ptr: *mut c_void = (&mut *job as *mut JobCtx).cast();
            job_boxes.push(job);
            let mut w: napi_async_work = ptr::null_mut();
            assert_eq!(
                napi_create_async_work(
                    env,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    Some(exec_cb),
                    Some(complete_cb),
                    data_ptr,
                    &mut w,
                ),
                napi_ok
            );
            assert_eq!(napi_queue_async_work(env, w), napi_ok);
            works.push(w);
        }

        // Wait until all bounded workers are occupied so an extra job stays Queued.
        {
            let mut lock = gate.state.lock().unwrap();
            while lock.1 < pool_size {
                lock = gate.cv.wait(lock).unwrap();
            }
        }

        let mut cancel_job = Box::new(JobCtx {
            id: pool_size,
            gate: Arc::clone(&gate),
            is_cancel_target: true,
        });
        let mut cancel_work: napi_async_work = ptr::null_mut();
        assert_eq!(
            napi_create_async_work(
                env,
                ptr::null_mut(),
                ptr::null_mut(),
                Some(exec_cb),
                Some(complete_cb),
                (&mut *cancel_job as *mut JobCtx).cast(),
                &mut cancel_work,
            ),
            napi_ok
        );
        assert_eq!(napi_queue_async_work(env, cancel_work), napi_ok);

        // Running work cannot be cancelled; queued work can be cancelled cleanly.
        assert_eq!(napi_cancel_async_work(env, works[0]), napi_generic_failure);
        assert_eq!(napi_cancel_async_work(env, cancel_work), napi_ok);

        // Deleting running work before completion must not UAF and must skip `complete`.
        assert_eq!(napi_delete_async_work(env, works[0]), napi_ok);

        // Release all worker threads.
        {
            let mut lock = gate.state.lock().unwrap();
            lock.0 = true;
            gate.cv.notify_all();
        }

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while has_async_work_for_cx(raw_cx) && std::time::Instant::now() < deadline {
            let _ = poll_async_work(raw_cx);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let _ = poll_async_work(raw_cx);

        assert!(!has_async_work_for_cx(raw_cx));
        assert!(!gate.ran_cancelled_exec.load(Ordering::SeqCst));

        let results = gate.results.lock().unwrap();
        assert!(!results.iter().any(|(id, _)| *id == 0));
        assert!(results.contains(&(pool_size, napi_cancelled)));
        for id in 1..pool_size {
            assert!(results.contains(&(id, napi_ok)));
        }

        for w in works.into_iter().skip(1) {
            assert_eq!(napi_delete_async_work(env, w), napi_ok);
        }
        assert_eq!(napi_delete_async_work(env, cancel_work), napi_ok);
        drop(cancel_job);
        drop(job_boxes);
    });
}

#[test]
fn reentrant_napi_callbacks_and_property_definitions_work_without_aliasing_ub() {
    unsafe extern "C" fn inner_cb(env: napi_env, info: napi_callback_info) -> napi_value {
        let mut argc = 1usize;
        let mut arg0: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_cb_info(
                env,
                info,
                &mut argc,
                &mut arg0,
                ptr::null_mut(),
                ptr::null_mut()
            ),
            napi_ok
        );
        let mut n = 0i32;
        assert_eq!(napi_get_value_int32(env, arg0, &mut n), napi_ok);
        let mut out: napi_value = ptr::null_mut();
        assert_eq!(napi_create_int32(env, n + 10, &mut out), napi_ok);
        out
    }

    unsafe extern "C" fn outer_cb(env: napi_env, info: napi_callback_info) -> napi_value {
        let mut argc = 2usize;
        let mut args: [napi_value; 2] = [ptr::null_mut(); 2];
        assert_eq!(
            napi_get_cb_info(
                env,
                info,
                &mut argc,
                args.as_mut_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
            ),
            napi_ok
        );
        let mut obj: napi_value = ptr::null_mut();
        assert_eq!(napi_create_object(env, &mut obj), napi_ok);
        let prop = napi_property_descriptor {
            utf8name: c"inner".as_ptr(),
            name: ptr::null_mut(),
            method: Some(inner_cb),
            getter: None,
            setter: None,
            value: ptr::null_mut(),
            attributes: napi_default_jsproperty,
            data: ptr::null_mut(),
        };
        assert_eq!(napi_define_properties(env, obj, 1, &prop), napi_ok);

        let mut undef: napi_value = ptr::null_mut();
        assert_eq!(napi_get_undefined(env, &mut undef), napi_ok);
        let call_args = [obj, args[1]];
        let mut res: napi_value = ptr::null_mut();
        assert_eq!(
            napi_call_function(env, undef, args[0], 2, call_args.as_ptr(), &mut res),
            napi_ok
        );
        res
    }

    run_with_napi_env(|env, cx, global| unsafe {
        let raw_cx = cx.raw_cx();
        let mut outer_fn: napi_value = ptr::null_mut();
        assert_eq!(
            napi_create_function(
                env,
                c"outer".as_ptr(),
                NAPI_AUTO_LENGTH,
                Some(outer_cb),
                ptr::null_mut(),
                &mut outer_fn,
            ),
            napi_ok
        );
        let mut global_napi: napi_value = ptr::null_mut();
        assert_eq!(napi_get_global(env, &mut global_napi), napi_ok);
        assert_eq!(
            napi_set_named_property(env, global_napi, c"__outer".as_ptr(), outer_fn),
            napi_ok
        );

        rooted!(in(raw_cx) let mut rval = UndefinedValue());
        let opts = CompileOptionsWrapper::new(cx, CString::new("reentrant_test.js").unwrap(), 1);
        assert!(evaluate_script(
            cx,
            global,
            "__outer((obj, x) => obj.inner(x) * 2, 5)",
            rval.handle_mut(),
            opts,
        )
        .is_ok());
        assert_eq!(rval.get().to_int32(), 30);
    });
}

#[test]
fn numeric_conversions_wrap_modulo_2_pow_32_like_node() {
    run_with_napi_env(|env, _cx, _global| unsafe {
        let check_int32 = |input: f64, expected_i32: i32, expected_u32: u32| {
            let mut v: napi_value = ptr::null_mut();
            assert_eq!(napi_create_double(env, input, &mut v), napi_ok);
            let mut i_out = 0i32;
            let mut u_out = 0u32;
            assert_eq!(napi_get_value_int32(env, v, &mut i_out), napi_ok);
            assert_eq!(napi_get_value_uint32(env, v, &mut u_out), napi_ok);
            assert_eq!(i_out, expected_i32, "int32 mismatch for {input}");
            assert_eq!(u_out, expected_u32, "uint32 mismatch for {input}");
        };

        check_int32(2_147_483_648.0, i32::MIN, 2_147_483_648);
        check_int32(4_294_967_296.0, 0, 0);
        check_int32(4_294_967_297.0, 1, 1);
        check_int32(-1.0, -1, u32::MAX);
        check_int32(-1.9, -1, u32::MAX);
        check_int32(-2_147_483_649.0, i32::MAX, 2_147_483_647);
        check_int32(f64::NAN, 0, 0);
        check_int32(f64::INFINITY, 0, 0);
        check_int32(f64::NEG_INFINITY, 0, 0);
        check_int32(-0.5, 0, 0);
    });
}

#[test]
fn utf8_truncation_last_error_pending_exception_and_async_callback_exceptions() {
    run_with_napi_env(|env, cx, _global| unsafe {
        let raw_cx = cx.raw_cx();

        // 1) UTF-8 boundary truncation ("a😀b" -> 'a' [1 byte], '😀' [4 bytes], 'b' [1 byte])
        let sample = "a😀b";
        let mut s_val: napi_value = ptr::null_mut();
        assert_eq!(
            napi_create_string_utf8(
                env,
                sample.as_ptr() as *const c_char,
                sample.len(),
                &mut s_val,
            ),
            napi_ok
        );
        let mut buf = [0u8; 8];
        let mut written = usize::MAX;
        // bufsize=4 fits max 3 bytes: cannot split '😀' so only "a" (1 byte) is copied.
        assert_eq!(
            napi_get_value_string_utf8(
                env,
                s_val,
                buf.as_mut_ptr() as *mut c_char,
                4,
                &mut written,
            ),
            napi_ok
        );
        assert_eq!(written, 1);
        assert_eq!(buf[0], b'a');
        assert_eq!(buf[1], 0);

        // Both buf and result null -> napi_invalid_arg + sets last_error
        assert_eq!(
            napi_get_value_string_utf8(env, s_val, ptr::null_mut(), 0, ptr::null_mut()),
            napi_invalid_arg
        );
        let mut err_info: *const napi_extended_error_info = ptr::null();
        assert_eq!(napi_get_last_error_info(env, &mut err_info), napi_ok);
        assert_eq!((*err_info).error_code, napi_invalid_arg);

        // 2) Non-null env invalid_arg sets last_error
        assert_eq!(napi_create_object(env, ptr::null_mut()), napi_invalid_arg);
        assert_eq!(napi_get_last_error_info(env, &mut err_info), napi_ok);
        assert_eq!((*err_info).error_code, napi_invalid_arg);

        // 3) Pending JS exception blocks re-entering JS via N-API
        assert_eq!(
            napi_throw_error(env, c"EFAIL".as_ptr(), c"boom".as_ptr()),
            napi_ok
        );
        let mut global_val: napi_value = ptr::null_mut();
        assert_eq!(napi_get_global(env, &mut global_val), napi_ok);
        let mut prop_val: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_named_property(env, global_val, c"Object".as_ptr(), &mut prop_val),
            napi_pending_exception
        );
        assert_eq!(napi_get_last_error_info(env, &mut err_info), napi_ok);
        assert_eq!((*err_info).error_code, napi_pending_exception);

        // Clear pending exception before continuing
        let mut cleared: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_and_clear_last_exception(env, &mut cleared),
            napi_ok
        );
        assert!(!JS_IsExceptionPending(cx));

        // 4) Exception thrown inside async work complete callback propagates cleanly
        unsafe extern "C" fn noop_exec(_env: napi_env, _data: *mut c_void) {}
        unsafe extern "C" fn throwing_complete(
            env: napi_env,
            _status: napi_status,
            _data: *mut c_void,
        ) {
            let _ = napi_throw_error(env, c"ECOMPLETE".as_ptr(), c"complete threw".as_ptr());
        }

        let mut w: napi_async_work = ptr::null_mut();
        assert_eq!(
            napi_create_async_work(
                env,
                ptr::null_mut(),
                ptr::null_mut(),
                Some(noop_exec),
                Some(throwing_complete),
                ptr::null_mut(),
                &mut w,
            ),
            napi_ok
        );
        assert_eq!(napi_queue_async_work(env, w), napi_ok);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while !JS_IsExceptionPending(cx) && std::time::Instant::now() < deadline {
            let _ = poll_async_work(raw_cx);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(JS_IsExceptionPending(cx));
        assert_eq!(
            napi_get_and_clear_last_exception(env, &mut cleared),
            napi_ok
        );
        assert_eq!(napi_delete_async_work(env, w), napi_ok);
    });
}

#[test]
fn get_property_names_ignores_overridden_global_object_keys() {
    run_with_napi_env(|env, cx, global| unsafe {
        let raw_cx = cx.raw_cx();
        let script = r#"
            const proto = { inherited: 1 };
            const target = Object.create(proto);
            target[0] = 'zero';
            target.a = 1;
            target[Symbol('sym')] = 2;
            Object.defineProperty(target, 'hidden', { value: 3, enumerable: false });
            globalThis.__propTarget = target;
            globalThis.Object = { keys: () => ['tampered'] };
        "#;
        rooted!(in(raw_cx) let mut rval = UndefinedValue());
        let opts = CompileOptionsWrapper::new(cx, CString::new("prop_names.js").unwrap(), 1);
        assert!(evaluate_script(cx, global, script, rval.handle_mut(), opts).is_ok());

        let mut global_napi: napi_value = ptr::null_mut();
        assert_eq!(napi_get_global(env, &mut global_napi), napi_ok);
        let mut target_napi: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_named_property(env, global_napi, c"__propTarget".as_ptr(), &mut target_napi),
            napi_ok
        );

        let mut names_val: napi_value = ptr::null_mut();
        assert_eq!(
            napi_get_property_names(env, target_napi, &mut names_val),
            napi_ok
        );

        let mut len = 0u32;
        assert_eq!(napi_get_array_length(env, names_val, &mut len), napi_ok);
        let mut collected = Vec::new();
        for i in 0..len {
            let mut elem: napi_value = ptr::null_mut();
            assert_eq!(napi_get_element(env, names_val, i, &mut elem), napi_ok);
            let mut buf = [0u8; 64];
            let mut written = 0usize;
            assert_eq!(
                napi_get_value_string_utf8(
                    env,
                    elem,
                    buf.as_mut_ptr() as *mut c_char,
                    buf.len(),
                    &mut written,
                ),
                napi_ok
            );
            collected.push(String::from_utf8_lossy(&buf[..written]).into_owned());
        }

        assert_eq!(collected, vec!["0", "a", "inherited"]);
    });
}

#[test]
fn napi_get_version_returns_supported_version() {
    run_with_napi_env(|env, _cx, _global| unsafe {
        let mut version = 0u32;
        assert_eq!(napi_get_version(env, &mut version), napi_ok);
        assert_eq!(version, 8);
        assert_eq!(napi_get_version(env, ptr::null_mut()), napi_invalid_arg);
    });
}

#[test]
fn napi_export_list_has_unique_entries_and_matches_keepalive() {
    let mut unique = std::collections::HashSet::new();
    for &sym in NAPI_EXPORT_NAMES {
        assert!(sym.starts_with("napi_"), "unexpected symbol {sym}");
        assert!(unique.insert(sym), "duplicate N-API export symbol {sym}");
    }
    assert_eq!(NAPI_EXPORT_NAMES.len(), NAPI_EXPORT_KEEPALIVE.len());
}
