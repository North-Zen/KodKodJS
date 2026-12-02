//! Native crypto and zlib bindings.

use std::ffi::CString;
use std::ptr::NonNull;

use md5::Md5;
use mozjs::context::JSContext;
use mozjs::conversions::jsstr_to_string;
use mozjs::jsapi::{self, JS_CallArgsFromVp};
use mozjs::jsval::{BooleanValue, JSVal, NullValue};
use rand::RngCore;
use sha2::{Digest, Sha256, Sha384, Sha512};
use uuid::Uuid;

use crate::{crypto, zlib};

use super::{arg_as_string, set_string_rval, NativeBinding};

pub(super) fn native_bindings() -> Vec<NativeBinding> {
    vec![
        ("__kod_crypto_hash", native_crypto_hash, 2),
        ("__kod_crypto_hash_hex", native_crypto_hash_hex, 2),
        ("__kod_crypto_hmac", native_crypto_hmac, 3),
        ("__kod_crypto_pbkdf2", native_crypto_pbkdf2, 5),
        (
            "__kod_crypto_timing_safe_equal",
            native_crypto_timing_safe_equal,
            2,
        ),
        ("__kod_crypto_cipher", native_crypto_cipher, 7),
        ("__kod_crypto_random_bytes", native_crypto_random_bytes, 1),
        ("__kod_crypto_random_uuid", native_crypto_random_uuid, 0),
        ("__kod_zlib_gzip", native_zlib_gzip, 1),
        ("__kod_zlib_gunzip", native_zlib_gunzip, 2),
        ("__kod_zlib_deflate", native_zlib_deflate, 1),
        ("__kod_zlib_inflate", native_zlib_inflate, 2),
    ]
}

unsafe extern "C" fn native_crypto_hash(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let algo_arg = *args.argv_.add(0);
            let data_arg = *args.argv_.add(1);

            let algo = if algo_arg.is_string() {
                jsstr_to_string(&cx_wrapped, NonNull::new(algo_arg.to_string()).unwrap())
            } else {
                "sha256".to_string()
            };

            let data = if data_arg.is_string() {
                jsstr_to_string(&cx_wrapped, NonNull::new(data_arg.to_string()).unwrap())
            } else {
                String::new()
            };

            let digest_hex = match algo.to_lowercase().as_str() {
                "sha256" => {
                    let mut hasher = Sha256::new();
                    hasher.update(data.as_bytes());
                    format!("{:x}", hasher.finalize())
                }
                "sha512" => {
                    let mut hasher = Sha512::new();
                    hasher.update(data.as_bytes());
                    format!("{:x}", hasher.finalize())
                }
                "sha384" => {
                    let mut hasher = Sha384::new();
                    hasher.update(data.as_bytes());
                    format!("{:x}", hasher.finalize())
                }
                "md5" => {
                    let mut hasher = Md5::new();
                    hasher.update(data.as_bytes());
                    format!("{:x}", hasher.finalize())
                }
                _ => {
                    let mut hasher = Sha256::new();
                    hasher.update(data.as_bytes());
                    format!("{:x}", hasher.finalize())
                }
            };

            set_string_rval(cx, vp, &digest_hex);
            return true;
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_crypto_random_bytes(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let size = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32().max(0) as usize
    } else {
        16
    };

    let mut bytes = vec![0u8; size];
    rand::thread_rng().fill_bytes(&mut bytes);
    let mut hex = String::with_capacity(size * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{:02x}", b);
    }
    set_string_rval(cx, vp, &hex);
    true
}

unsafe extern "C" fn native_crypto_random_uuid(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let id = Uuid::new_v4().to_string();
    set_string_rval(cx, vp, &id);
    true
}

unsafe extern "C" fn native_crypto_hash_hex(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let algo = arg_as_string(&cx_wrapped, *args.argv_.add(0));
            let data_hex = arg_as_string(&cx_wrapped, *args.argv_.add(1));
            match crypto::hash_hex(&algo, &data_hex) {
                Ok(hex) => set_string_rval(cx, vp, &hex),
                Err(_) => set_string_rval(cx, vp, ""),
            }
            return true;
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_crypto_hmac(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 3 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let algo = arg_as_string(&cx_wrapped, *args.argv_.add(0));
            let key_hex = arg_as_string(&cx_wrapped, *args.argv_.add(1));
            let data_hex = arg_as_string(&cx_wrapped, *args.argv_.add(2));
            match crypto::hmac_hex(&algo, &key_hex, &data_hex) {
                Ok(hex) => set_string_rval(cx, vp, &hex),
                Err(_) => set_string_rval(cx, vp, ""),
            }
            return true;
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_crypto_pbkdf2(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 5 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let pass_hex = arg_as_string(&cx_wrapped, *args.argv_.add(0));
            let salt_hex = arg_as_string(&cx_wrapped, *args.argv_.add(1));
            let iters_val = *args.argv_.add(2);
            let iterations = if iters_val.is_int32() {
                iters_val.to_int32().max(1) as u32
            } else if iters_val.is_double() {
                iters_val.to_double().max(1.0) as u32
            } else {
                1
            };
            let keylen_val = *args.argv_.add(3);
            let keylen = if keylen_val.is_int32() {
                keylen_val.to_int32().max(0) as usize
            } else if keylen_val.is_double() {
                keylen_val.to_double().max(0.0) as usize
            } else {
                32
            };
            let digest = arg_as_string(&cx_wrapped, *args.argv_.add(4));
            match crypto::pbkdf2_hex(&pass_hex, &salt_hex, iterations, keylen, &digest) {
                Ok(hex) => set_string_rval(cx, vp, &hex),
                Err(_) => set_string_rval(cx, vp, ""),
            }
            return true;
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_crypto_timing_safe_equal(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let a_hex = arg_as_string(&cx_wrapped, *args.argv_.add(0));
            let b_hex = arg_as_string(&cx_wrapped, *args.argv_.add(1));
            match crypto::timing_safe_equal_hex(&a_hex, &b_hex) {
                Ok(eq) => {
                    *vp = BooleanValue(eq);
                    return true;
                }
                Err(_) => {
                    jsapi::JS_ReportErrorASCII(
                        cx,
                        c"ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH: Input buffers must have the same byte length".as_ptr(),
                    );
                    return false;
                }
            }
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_crypto_cipher(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 7 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let algo = arg_as_string(&cx_wrapped, *args.argv_.add(0));
            let key_hex = arg_as_string(&cx_wrapped, *args.argv_.add(1));
            let iv_hex = arg_as_string(&cx_wrapped, *args.argv_.add(2));
            let data_hex = arg_as_string(&cx_wrapped, *args.argv_.add(3));
            let aad_hex = arg_as_string(&cx_wrapped, *args.argv_.add(4));
            let tag_hex = arg_as_string(&cx_wrapped, *args.argv_.add(5));
            let is_encrypt = (*args.argv_.add(6)).is_boolean() && (*args.argv_.add(6)).to_boolean();
            let padded = if args.argc_ >= 8 && (*args.argv_.add(7)).is_boolean() {
                (*args.argv_.add(7)).to_boolean()
            } else {
                true
            };
            let json = crypto::cipher_op_with_padding(
                &algo, &key_hex, &iv_hex, &data_hex, &aad_hex, &tag_hex, is_encrypt, padded,
            );
            set_string_rval(cx, vp, &json);
            return true;
        }
    }
    set_string_rval(cx, vp, r#"{"ok":false,"error":"Invalid arguments"}"#);
    true
}

unsafe extern "C" fn native_zlib_gzip(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        if arg.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let hex_in = jsstr_to_string(&cx_wrapped, NonNull::new(arg.to_string()).unwrap());
                if let Some(bytes) = zlib::hex_to_bytes(&hex_in) {
                    if let Ok(compressed) = zlib::gzip_compress(&bytes) {
                        let hex_out = zlib::bytes_to_hex(&compressed);
                        set_string_rval(cx, vp, &hex_out);
                        return true;
                    }
                }
            }
        }
    }
    set_string_rval(cx, vp, "");
    true
}

unsafe fn native_zlib_decompress_impl(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
    is_gzip: bool,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let max_output_len = if args.argc_ >= 2 {
        let limit_val = *args.argv_.add(1);
        if limit_val.is_int32() && limit_val.to_int32() > 0 {
            limit_val.to_int32() as usize
        } else if limit_val.is_double()
            && limit_val.to_double().is_finite()
            && limit_val.to_double() > 0.0
        {
            limit_val.to_double() as usize
        } else {
            zlib::DEFAULT_MAX_OUTPUT_LENGTH
        }
    } else {
        zlib::DEFAULT_MAX_OUTPUT_LENGTH
    };

    if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        if arg.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let hex_in = jsstr_to_string(&cx_wrapped, NonNull::new(arg.to_string()).unwrap());
                if let Some(bytes) = zlib::hex_to_bytes(&hex_in) {
                    let res = if is_gzip {
                        zlib::gzip_decompress_with_limit(&bytes, max_output_len)
                    } else {
                        zlib::deflate_decompress_with_limit(&bytes, max_output_len)
                    };
                    match res {
                        Ok(decompressed) => {
                            let hex_out = zlib::bytes_to_hex(&decompressed);
                            set_string_rval(cx, vp, &hex_out);
                            return true;
                        }
                        Err(err) => {
                            let c_err = CString::new(err).unwrap_or_else(|_| {
                                CString::new("Zlib decompress failed").unwrap()
                            });
                            jsapi::JS_ReportErrorASCII(cx, c"%s".as_ptr(), c_err.as_ptr());
                            return false;
                        }
                    }
                }
            }
        }
    }
    set_string_rval(cx, vp, "");
    true
}

unsafe extern "C" fn native_zlib_gunzip(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    native_zlib_decompress_impl(cx, argc, vp, true)
}

unsafe extern "C" fn native_zlib_deflate(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let arg = *args.argv_.add(0);
        if arg.is_string() {
            if let Some(cx_non_null) = NonNull::new(cx) {
                let cx_wrapped = JSContext::from_ptr(cx_non_null);
                let hex_in = jsstr_to_string(&cx_wrapped, NonNull::new(arg.to_string()).unwrap());
                if let Some(bytes) = zlib::hex_to_bytes(&hex_in) {
                    if let Ok(compressed) = zlib::deflate_compress(&bytes) {
                        let hex_out = zlib::bytes_to_hex(&compressed);
                        set_string_rval(cx, vp, &hex_out);
                        return true;
                    }
                }
            }
        }
    }
    set_string_rval(cx, vp, "");
    true
}

unsafe extern "C" fn native_zlib_inflate(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    native_zlib_decompress_impl(cx, argc, vp, false)
}
