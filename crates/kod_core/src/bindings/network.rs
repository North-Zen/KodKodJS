//! Native network, HTTP/HTTPS, HTTP/2, WebSocket, Net, Dgram, TLS, and DNS bindings.

use std::collections::HashMap;
use std::ptr::NonNull;

use mozjs::context::JSContext;
use mozjs::conversions::jsstr_to_string;
use mozjs::jsapi::{self, JS_CallArgsFromVp};
use mozjs::jsval::{BooleanValue, DoubleValue, Int32Value, JSVal, NullValue, UndefinedValue};

use crate::{dgram, http, http2, net, tls, ws, zlib};

use super::{
    arg_as_string, bytes_to_uint8array, get_string_arg, get_u64_arg, js_arg_opt_u64,
    js_val_to_bytes, set_string_rval, NativeBinding,
};

pub(super) fn native_bindings() -> Vec<NativeBinding> {
    vec![
        ("__kod_http_listen", native_http_listen, 2),
        ("__kod_http_poll_requests", native_http_poll_requests, 0),
        ("__kod_http_respond", native_http_respond, 4),
        ("__kod_http_close", native_http_close, 1),
        ("__kod_http_take_bytes", native_http_take_bytes, 1),
        ("__kod_http_destroy", native_http_destroy, 1),
        ("__kod_http_address", native_http_address, 1),
        ("__kod_http_client_request", native_http_client_request, 6),
        (
            "__kod_http_poll_client_responses",
            native_http_poll_client_responses,
            0,
        ),
        ("__kod_https_listen", native_https_listen, 4),
        ("__kod_h2_listen", native_h2_listen, 4),
        ("__kod_h2_poll_requests", native_h2_poll_requests, 0),
        ("__kod_h2_respond", native_h2_respond, 4),
        ("__kod_h2_close_server", native_h2_close_server, 1),
        ("__kod_h2_connect", native_h2_connect, 2),
        ("__kod_h2_request", native_h2_request, 5),
        ("__kod_h2_close", native_h2_close, 1),
        (
            "__kod_h2_poll_client_events",
            native_h2_poll_client_events,
            0,
        ),
        ("__kod_ws_connect", native_ws_connect, 1),
        ("__kod_ws_send", native_ws_send, 3),
        ("__kod_ws_close", native_ws_close, 3),
        ("__kod_ws_server_start", native_ws_server_start, 2),
        ("__kod_ws_server_close", native_ws_server_close, 1),
        ("__kod_ws_poll_events", native_ws_poll_events, 0),
        ("__kod_net_server_listen", native_net_server_listen, 2),
        ("__kod_net_server_close", native_net_server_close, 1),
        ("__kod_net_server_address", native_net_server_address, 1),
        ("__kod_net_connect", native_net_connect, 2),
        ("__kod_net_write", native_net_write, 2),
        ("__kod_net_close", native_net_close, 1),
        ("__kod_net_poll_events", native_net_poll_events, 0),
        ("__kod_dgram_create", native_dgram_create, 1),
        ("__kod_dgram_bind", native_dgram_bind, 3),
        ("__kod_dgram_send", native_dgram_send, 4),
        ("__kod_dgram_address", native_dgram_address, 1),
        ("__kod_dgram_close", native_dgram_close, 1),
        ("__kod_dgram_poll_events", native_dgram_poll_events, 0),
        ("__kod_tls_connect", native_tls_connect, 3),
        ("__kod_tls_write", native_tls_write, 2),
        ("__kod_tls_close", native_tls_close, 1),
        ("__kod_tls_server_listen", native_tls_server_listen, 4),
        ("__kod_tls_server_close", native_tls_server_close, 1),
        ("__kod_tls_poll_events", native_tls_poll_events, 0),
        ("__kod_dns_lookup", native_dns_lookup, 2),
        ("__kod_dns_lookup_async", native_dns_lookup_async, 3),
        ("__kod_dns_poll_results", native_dns_poll_results, 0),
        ("__kod_dns_has_pending", native_dns_has_pending, 0),
    ]
}

unsafe extern "C" fn native_http_listen(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32() as u16
    } else {
        3000
    };

    let host = if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() {
        get_string_arg(cx, &args, 1)
    } else {
        "0.0.0.0".to_string()
    };

    match http::start_listener(port, &host) {
        Ok(id) => *vp = Int32Value(id as i32),
        Err(err) => {
            tracing::error!("Failed to start HTTP server: {}", err);
            *vp = Int32Value(-1);
        }
    }
    true
}

unsafe extern "C" fn native_http_poll_requests(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = http::poll_requests();
    set_string_rval(cx, vp, &json);
    true
}

fn parse_http_headers_json(headers_json: &str) -> Vec<(String, String)> {
    if let Ok(pairs) = serde_json::from_str::<Vec<(String, String)>>(headers_json) {
        return pairs;
    }
    if let Ok(map) =
        serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(headers_json)
    {
        let mut out = Vec::new();
        for (k, v) in map {
            match v {
                serde_json::Value::Array(items) => {
                    for item in items {
                        match item {
                            serde_json::Value::String(s) => out.push((k.clone(), s)),
                            serde_json::Value::Null => {}
                            other => out.push((k.clone(), other.to_string())),
                        }
                    }
                }
                serde_json::Value::String(s) => out.push((k, s)),
                serde_json::Value::Null => {}
                other => out.push((k, other.to_string())),
            }
        }
        return out;
    }
    Vec::new()
}

unsafe extern "C" fn native_http_respond(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 4 && !cx.is_null() {
        let req_id = js_arg_opt_u64(*args.argv_.add(0)).unwrap_or(0);
        let status_val = *args.argv_.add(1);
        let status = if status_val.is_int32() {
            status_val.to_int32() as u16
        } else {
            200
        };
        let headers_val = *args.argv_.add(2);
        let headers_json = if headers_val.is_string() {
            get_string_arg(cx, &args, 2)
        } else {
            "[]".to_string()
        };
        let body_val = *args.argv_.add(3);
        let body = if body_val.is_null_or_undefined() {
            Vec::new()
        } else {
            js_val_to_bytes(cx, body_val)
        };
        let headers = parse_http_headers_json(&headers_json);
        let ok = http::send_response(req_id, status, headers, body);
        *vp = BooleanValue(ok);
        return true;
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_h2_listen(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32() as u16
    } else {
        0
    };

    if cx.is_null() {
        set_string_rval(cx, vp, "{\"error\":\"No JSContext\"}");
        return true;
    }
    let host = if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() {
        get_string_arg(cx, &args, 1)
    } else {
        "127.0.0.1".to_string()
    };
    let cert_pem = get_string_arg(cx, &args, 2);
    let key_pem = get_string_arg(cx, &args, 3);

    let json = match http2::start_server(port, &host, &cert_pem, &key_pem) {
        Ok((id, actual_port)) => format!("{{\"id\":{},\"port\":{}}}", id, actual_port),
        Err(err) => serde_json::json!({ "error": err }).to_string(),
    };
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_h2_poll_requests(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = http2::poll_server_requests();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_h2_respond(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 4 && !cx.is_null() {
        let stream_id = get_u64_arg(&args, 0);
        let status_val = *args.argv_.add(1);
        let status = if status_val.is_int32() {
            status_val.to_int32() as u16
        } else {
            200
        };
        let headers_val = *args.argv_.add(2);
        let headers_json = if headers_val.is_string() {
            get_string_arg(cx, &args, 2)
        } else {
            "{}".to_string()
        };
        let body_b64 = get_string_arg(cx, &args, 3);
        let headers: HashMap<String, String> =
            serde_json::from_str(&headers_json).unwrap_or_default();
        let ok = http2::send_response(stream_id, status, headers, &body_b64);
        *vp = BooleanValue(ok);
        return true;
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_h2_close_server(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let server_id = get_u64_arg(&args, 0);
        *vp = BooleanValue(http2::close_server(server_id));
        return true;
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_h2_connect(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 && !cx.is_null() {
        let url = get_string_arg(cx, &args, 0);
        let reject_unauthorized = if args.argc_ >= 2 && (*args.argv_.add(1)).is_boolean() {
            (*args.argv_.add(1)).to_boolean()
        } else {
            true
        };
        let json = match http2::connect_client(&url, reject_unauthorized) {
            Ok(id) => format!("{{\"id\":{}}}", id),
            Err(err) => serde_json::json!({ "error": err }).to_string(),
        };
        set_string_rval(cx, vp, &json);
        return true;
    }
    set_string_rval(cx, vp, "{\"error\":\"Missing URL\"}");
    true
}

unsafe extern "C" fn native_h2_request(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 5 && !cx.is_null() {
        let session_id = get_u64_arg(&args, 0);
        let method = if (*args.argv_.add(1)).is_string() {
            get_string_arg(cx, &args, 1)
        } else {
            "GET".to_string()
        };
        let path = if (*args.argv_.add(2)).is_string() {
            get_string_arg(cx, &args, 2)
        } else {
            "/".to_string()
        };
        let headers_json = if (*args.argv_.add(3)).is_string() {
            get_string_arg(cx, &args, 3)
        } else {
            "{}".to_string()
        };
        let body_b64 = get_string_arg(cx, &args, 4);
        let headers: HashMap<String, String> =
            serde_json::from_str(&headers_json).unwrap_or_default();
        let json = match http2::client_request(session_id, &method, &path, headers, &body_b64) {
            Ok(stream_id) => format!("{{\"stream_id\":{}}}", stream_id),
            Err(err) => serde_json::json!({ "error": err }).to_string(),
        };
        set_string_rval(cx, vp, &json);
        return true;
    }
    set_string_rval(cx, vp, "{\"error\":\"Invalid arguments\"}");
    true
}

unsafe extern "C" fn native_h2_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let session_id = get_u64_arg(&args, 0);
        *vp = BooleanValue(http2::close_client(session_id));
        return true;
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_h2_poll_client_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = http2::poll_client_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_http_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        http::stop_server(get_u64_arg(&args, 0));
    }
    *vp = BooleanValue(true);
    true
}

unsafe extern "C" fn native_http_take_bytes(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        if let Some(chunk_id) = js_arg_opt_u64(*args.argv_.add(0)) {
            if let Some(bytes) = http::take_body_bytes(chunk_id) {
                if let Some(val) = bytes_to_uint8array(cx, &bytes) {
                    *vp = val;
                    return true;
                }
            }
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_http_destroy(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let ok = if args.argc_ >= 1 {
        js_arg_opt_u64(*args.argv_.add(0))
            .map(http::destroy_request_socket)
            .unwrap_or(false)
    } else {
        false
    };
    *vp = BooleanValue(ok);
    true
}

unsafe extern "C" fn native_http_address(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        if let Some(server_id) = js_arg_opt_u64(*args.argv_.add(0)) {
            if let Some(addr) = http::get_server_addr(server_id) {
                let family = if addr.is_ipv6() { "IPv6" } else { "IPv4" };
                let json = serde_json::json!({
                    "address": addr.ip().to_string(),
                    "family": family,
                    "port": addr.port(),
                })
                .to_string();
                set_string_rval(cx, vp, &json);
                return true;
            }
        }
    }
    *vp = NullValue();
    true
}

unsafe extern "C" fn native_ws_connect(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let url = arg_as_string(&cx_wrapped, *args.argv_.add(0));
            let id = ws::ws_connect(&url);
            *vp = DoubleValue(id as f64);
            return true;
        }
    }
    *vp = DoubleValue(0.0);
    true
}

unsafe extern "C" fn native_ws_send(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 3 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let id = get_u64_arg(&args, 0);
            let is_binary = (*args.argv_.add(1)).is_boolean() && (*args.argv_.add(1)).to_boolean();
            let data = arg_as_string(&cx_wrapped, *args.argv_.add(2));
            let ok = ws::ws_send(id, is_binary, &data).is_ok();
            *vp = BooleanValue(ok);
            return true;
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_ws_close(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            let id = get_u64_arg(&args, 0);
            let code = if args.argc_ >= 2 && (*args.argv_.add(1)).is_int32() {
                let c = (*args.argv_.add(1)).to_int32();
                (c >= 1000).then_some(c as u16)
            } else {
                None
            };
            let reason = if args.argc_ >= 3 {
                arg_as_string(&cx_wrapped, *args.argv_.add(2))
            } else {
                String::new()
            };
            ws::ws_close(id, code, &reason);
        }
    }
    *vp = UndefinedValue();
    true
}

unsafe extern "C" fn native_ws_server_start(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32().max(0) as u16
    } else {
        0
    };
    let host = if args.argc_ >= 2 {
        if let Some(cx_non_null) = NonNull::new(cx) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            arg_as_string(&cx_wrapped, *args.argv_.add(1))
        } else {
            "127.0.0.1".to_string()
        }
    } else {
        "127.0.0.1".to_string()
    };

    let json = match ws::ws_server_start(port, &host) {
        Ok((server_id, bound_port)) => {
            format!(
                r#"{{"ok":true,"server_id":{},"port":{}}}"#,
                server_id, bound_port
            )
        }
        Err(err) => serde_json::json!({ "ok": false, "error": err }).to_string(),
    };
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_ws_server_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        ws::ws_server_close(get_u64_arg(&args, 0));
    }
    *vp = UndefinedValue();
    true
}

unsafe extern "C" fn native_ws_poll_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = ws::poll_ws_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_http_client_request(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 4 && !cx.is_null() {
        let id = get_u64_arg(&args, 0);
        let method = if (*args.argv_.add(1)).is_string() {
            get_string_arg(cx, &args, 1)
        } else {
            "GET".to_string()
        };
        let url_str = get_string_arg(cx, &args, 2);
        let headers_json = if (*args.argv_.add(3)).is_string() {
            get_string_arg(cx, &args, 3)
        } else {
            "{}".to_string()
        };
        let body_val = if args.argc_ >= 5 {
            *args.argv_.add(4)
        } else {
            UndefinedValue()
        };
        let body = if body_val.is_null_or_undefined() {
            None
        } else {
            Some(js_val_to_bytes(cx, body_val))
        };
        let headers = parse_http_headers_json(&headers_json);
        let reject_unauthorized = if args.argc_ >= 6 && (*args.argv_.add(5)).is_boolean() {
            (*args.argv_.add(5)).to_boolean()
        } else {
            true
        };

        http::send_client_request(id, method, url_str, headers, body, reject_unauthorized);
        *vp = BooleanValue(true);
        return true;
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_https_listen(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32() as u16
    } else {
        443
    };
    if cx.is_null() {
        *vp = Int32Value(-1);
        return true;
    }
    let host = if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() {
        get_string_arg(cx, &args, 1)
    } else {
        "0.0.0.0".to_string()
    };
    let cert_pem = get_string_arg(cx, &args, 2);
    let key_pem = get_string_arg(cx, &args, 3);

    match http::start_https_listener(port, &host, &cert_pem, &key_pem) {
        Ok(id) => *vp = Int32Value(id as i32),
        Err(err) => {
            tracing::error!("Failed to start HTTPS server: {}", err);
            *vp = Int32Value(-1);
        }
    }
    true
}

unsafe extern "C" fn native_http_poll_client_responses(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = http::poll_client_responses();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_net_server_listen(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32() as u16
    } else {
        0
    };
    let host = if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() {
        get_string_arg(cx, &args, 1)
    } else {
        "0.0.0.0".to_string()
    };

    match net::start_net_server(port, &host) {
        Ok(id) => *vp = Int32Value(id as i32),
        Err(_) => *vp = Int32Value(-1),
    }
    true
}

unsafe extern "C" fn native_net_server_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        net::close_net_server(get_u64_arg(&args, 0));
    }
    *vp = BooleanValue(true);
    true
}

unsafe extern "C" fn native_net_server_address(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let id = get_u64_arg(&args, 0);
    if let Some(addr) = net::get_net_server_addr(id) {
        let family = if addr.is_ipv6() { "IPv6" } else { "IPv4" };
        let json = serde_json::json!({
            "address": addr.ip().to_string(),
            "family": family,
            "port": addr.port(),
        })
        .to_string();
        set_string_rval(cx, vp, &json);
    } else {
        set_string_rval(cx, vp, "null");
    }
    true
}

unsafe extern "C" fn native_net_connect(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32() as u16
    } else {
        0
    };
    let host = if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() {
        get_string_arg(cx, &args, 1)
    } else {
        "127.0.0.1".to_string()
    };

    let socket_id = net::connect_net_socket(port, &host);
    *vp = Int32Value(socket_id as i32);
    true
}

unsafe extern "C" fn native_net_write(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() && !cx.is_null() {
        let socket_id = get_u64_arg(&args, 0);
        let hex_str = get_string_arg(cx, &args, 1);
        if let Some(bytes) = zlib::hex_to_bytes(&hex_str) {
            let ok = net::write_net_socket(socket_id, bytes);
            *vp = BooleanValue(ok);
            return true;
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_net_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        net::close_net_socket(get_u64_arg(&args, 0));
    }
    *vp = BooleanValue(true);
    true
}

unsafe extern "C" fn native_net_poll_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = net::poll_net_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_dgram_create(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let type_str = if args.argc_ >= 1 && (*args.argv_.add(0)).is_string() {
        get_string_arg(cx, &args, 0)
    } else {
        "udp4".to_string()
    };
    let id = dgram::dgram_create(&type_str);
    *vp = DoubleValue(id as f64);
    true
}

unsafe extern "C" fn native_dgram_bind(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 3 && (*args.argv_.add(2)).is_string() && !cx.is_null() {
        let id = (*args.argv_.add(0)).to_number() as u64;
        let port = (*args.argv_.add(1)).to_number() as u16;
        let host = get_string_arg(cx, &args, 2);
        let res = dgram::dgram_bind(id, port, &host);
        set_string_rval(cx, vp, &res);
        return true;
    }
    set_string_rval(cx, vp, r#"{"ok":false,"error":"Invalid arguments"}"#);
    true
}

unsafe extern "C" fn native_dgram_send(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 4
        && (*args.argv_.add(1)).is_string()
        && (*args.argv_.add(3)).is_string()
        && !cx.is_null()
    {
        let id = (*args.argv_.add(0)).to_number() as u64;
        let data_hex = get_string_arg(cx, &args, 1);
        let port = (*args.argv_.add(2)).to_number() as u16;
        let host = get_string_arg(cx, &args, 3);
        let res = dgram::dgram_send(id, &data_hex, port, &host);
        set_string_rval(cx, vp, &res);
        return true;
    }
    set_string_rval(cx, vp, r#"{"ok":false,"error":"Invalid arguments"}"#);
    true
}

unsafe extern "C" fn native_dgram_address(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        let id = (*args.argv_.add(0)).to_number() as u64;
        let res = dgram::dgram_address(id);
        set_string_rval(cx, vp, &res);
        return true;
    }
    set_string_rval(cx, vp, r#"{"ok":false,"error":"Invalid arguments"}"#);
    true
}

unsafe extern "C" fn native_dgram_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let ok = if args.argc_ >= 1 {
        let id = (*args.argv_.add(0)).to_number() as u64;
        dgram::dgram_close(id)
    } else {
        false
    };
    *vp = BooleanValue(ok);
    true
}

unsafe extern "C" fn native_dgram_poll_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = dgram::dgram_poll_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_tls_connect(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if cx.is_null() {
        *vp = Int32Value(-1);
        return true;
    }
    let host = if args.argc_ >= 1 && (*args.argv_.add(0)).is_string() {
        get_string_arg(cx, &args, 0)
    } else {
        "127.0.0.1".to_string()
    };
    let port = if args.argc_ >= 2 && (*args.argv_.add(1)).is_int32() {
        (*args.argv_.add(1)).to_int32() as u16
    } else if args.argc_ >= 2 && (*args.argv_.add(1)).is_double() {
        (*args.argv_.add(1)).to_double() as u16
    } else {
        443
    };
    let options_json = if args.argc_ >= 3 && (*args.argv_.add(2)).is_string() {
        get_string_arg(cx, &args, 2)
    } else {
        "{}".to_string()
    };

    let socket_id = tls::connect_tls_socket(&host, port, &options_json);
    *vp = Int32Value(socket_id as i32);
    true
}

unsafe extern "C" fn native_tls_write(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() && !cx.is_null() {
        let socket_id = get_u64_arg(&args, 0);
        let hex_str = get_string_arg(cx, &args, 1);
        if let Some(bytes) = zlib::hex_to_bytes(&hex_str) {
            let ok = tls::write_tls_socket(socket_id, bytes);
            *vp = BooleanValue(ok);
            return true;
        }
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_tls_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        tls::close_tls_socket(get_u64_arg(&args, 0));
    }
    *vp = BooleanValue(true);
    true
}

unsafe extern "C" fn native_tls_server_listen(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let port = if args.argc_ >= 1 && (*args.argv_.add(0)).is_int32() {
        (*args.argv_.add(0)).to_int32() as u16
    } else {
        443
    };
    if cx.is_null() {
        *vp = Int32Value(-1);
        return true;
    }
    let host = if args.argc_ >= 2 && (*args.argv_.add(1)).is_string() {
        get_string_arg(cx, &args, 1)
    } else {
        "0.0.0.0".to_string()
    };
    let cert_pem = get_string_arg(cx, &args, 2);
    let key_pem = get_string_arg(cx, &args, 3);

    match tls::start_tls_server(port, &host, &cert_pem, &key_pem) {
        Ok(id) => *vp = Int32Value(id as i32),
        Err(err) => {
            tracing::error!("Failed to start TLS server: {}", err);
            *vp = Int32Value(-1);
        }
    }
    true
}

unsafe extern "C" fn native_tls_server_close(
    _cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 1 {
        tls::close_tls_server(get_u64_arg(&args, 0));
    }
    *vp = BooleanValue(true);
    true
}

unsafe extern "C" fn native_tls_poll_events(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = tls::poll_tls_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_dns_lookup(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    let host = if args.argc_ >= 1 && (*args.argv_.add(0)).is_string() {
        if let (Some(non_null), Some(cx_non_null)) = (
            NonNull::new((*args.argv_.add(0)).to_string()),
            NonNull::new(cx),
        ) {
            let cx_wrapped = JSContext::from_ptr(cx_non_null);
            jsstr_to_string(&cx_wrapped, non_null)
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    let family = if args.argc_ >= 2 && (*args.argv_.add(1)).is_int32() {
        (*args.argv_.add(1)).to_int32() as u8
    } else {
        0
    };

    match crate::dns::lookup_sync(&host, family) {
        Ok(entries) => {
            let json = serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_string());
            set_string_rval(cx, vp, &json);
        }
        Err(_) => *vp = NullValue(),
    }
    true
}

unsafe extern "C" fn native_dns_lookup_async(
    cx: *mut jsapi::JSContext,
    argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let args = JS_CallArgsFromVp(argc, vp);
    if args.argc_ >= 2 {
        let id = get_u64_arg(&args, 0);
        let host = get_string_arg(cx, &args, 1);
        let family = if args.argc_ >= 3 && (*args.argv_.add(2)).is_int32() {
            (*args.argv_.add(2)).to_int32().max(0) as u8
        } else {
            0
        };
        crate::dns::start_lookup_async(id, host, family);
        *vp = BooleanValue(true);
        return true;
    }
    *vp = BooleanValue(false);
    true
}

unsafe extern "C" fn native_dns_poll_results(
    cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    let json = crate::dns::poll_lookup_events();
    set_string_rval(cx, vp, &json);
    true
}

unsafe extern "C" fn native_dns_has_pending(
    _cx: *mut jsapi::JSContext,
    _argc: std::os::raw::c_uint,
    vp: *mut JSVal,
) -> bool {
    *vp = BooleanValue(crate::dns::has_pending_lookups());
    true
}
