//! HTTP Server and Client implementation for KodKodJS
//!
//! Provides Tokio-based async TCP listening, HTTP/1.1 request/response parsing,
//! response dispatching for `node:http`, and outbound client HTTP requests (`fetch`).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::oneshot;

pub use crate::net_common::bind_reuseport_listener;

#[derive(serde::Serialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HttpServerEvent {
    Request {
        id: u64,
        server_id: u64,
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        remote_addr: Option<String>,
        remote_port: Option<u16>,
        remote_family: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        no_body: bool,
    },
    BodyChunk {
        id: u64,
        chunk_id: u64,
    },
    BodyEnd {
        id: u64,
    },
    Aborted {
        id: u64,
    },
}

pub struct HttpResponseItem {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(serde::Serialize, Clone, Debug)]
pub struct HttpClientResponseItem {
    pub id: u64,
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body_chunk_id: Option<u64>,
    pub error: Option<String>,
}

static NEXT_SERVER_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_CHUNK_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_SERVERS: crate::runtime_state::ScopedCounter =
    crate::runtime_state::ScopedCounter::new();

static INCOMING_REQUESTS: crate::runtime_state::ScopedEventQueue<HttpServerEvent> =
    crate::runtime_state::ScopedEventQueue::new();
static HTTP_BODY_CHUNKS: LazyLock<Mutex<HashMap<u64, Vec<u8>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static PENDING_SOCKETS: LazyLock<Mutex<HashMap<u64, std::sync::Arc<tokio::sync::Notify>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static PENDING_RESPONSES: LazyLock<Mutex<HashMap<u64, oneshot::Sender<HttpResponseItem>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static SERVER_SHUTDOWNS: LazyLock<crate::net_common::ServerShutdownMap> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static SERVER_OWNERS: LazyLock<Mutex<HashMap<u64, crate::runtime_state::RuntimeId>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static SERVER_ADDRS: LazyLock<Mutex<HashMap<u64, SocketAddr>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static CLIENT_RESPONSES: crate::runtime_state::ScopedEventQueue<HttpClientResponseItem> =
    crate::runtime_state::ScopedEventQueue::new();
static ACTIVE_CLIENT_REQUESTS: crate::runtime_state::ScopedCounter =
    crate::runtime_state::ScopedCounter::new();

static TOKIO_RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

pub fn get_runtime() -> &'static tokio::runtime::Runtime {
    TOKIO_RT.get_or_init(|| {
        let workers = kod_tuner::PoolSizing::detect().io_worker_threads;
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(workers)
            .enable_all()
            .build()
            .expect("Failed to initialize Tokio runtime for HTTP")
    })
}

pub fn start_listener(port: u16, host: &str) -> Result<u64, String> {
    let runtime_id = crate::runtime_state::current_runtime_id();
    let server_id = NEXT_SERVER_ID.fetch_add(1, Ordering::SeqCst);
    let bound = crate::net_common::prepare_tcp_server(port, host, server_id, &SERVER_SHUTDOWNS)?;
    SERVER_OWNERS.lock().unwrap().insert(server_id, runtime_id);
    ACTIVE_SERVERS.inc(runtime_id);
    SERVER_ADDRS
        .lock()
        .unwrap()
        .insert(server_id, bound.bound_addr);

    crate::net_common::spawn_tcp_accept_loop(
        get_runtime(),
        "HTTP",
        bound,
        true,
        move |mut socket, addr| {
            let _ = socket.set_nodelay(true);
            tokio::spawn(async move {
                handle_connection(runtime_id, server_id, &mut socket, Some(addr)).await;
            });
        },
        || {},
    );

    Ok(server_id)
}

pub fn start_https_listener(
    port: u16,
    host: &str,
    cert_pem: &str,
    key_pem: &str,
) -> Result<u64, String> {
    let server_config = crate::tls::build_server_config(cert_pem, key_pem)?;
    let acceptor = tokio_rustls::TlsAcceptor::from(server_config);

    let runtime_id = crate::runtime_state::current_runtime_id();
    let server_id = NEXT_SERVER_ID.fetch_add(1, Ordering::SeqCst);
    let bound = crate::net_common::prepare_tcp_server(port, host, server_id, &SERVER_SHUTDOWNS)?;
    SERVER_OWNERS.lock().unwrap().insert(server_id, runtime_id);
    ACTIVE_SERVERS.inc(runtime_id);
    SERVER_ADDRS
        .lock()
        .unwrap()
        .insert(server_id, bound.bound_addr);

    crate::net_common::spawn_tcp_accept_loop(
        get_runtime(),
        "HTTPS",
        bound,
        true,
        move |tcp_stream, addr| {
            let _ = tcp_stream.set_nodelay(true);
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                match acceptor.accept(tcp_stream).await {
                    Ok(mut tls_stream) => {
                        handle_connection(runtime_id, server_id, &mut tls_stream, Some(addr)).await;
                    }
                    Err(e) => {
                        tracing::debug!("HTTPS handshake failed: {}", e);
                    }
                }
            });
        },
        || {},
    );

    Ok(server_id)
}

fn find_header_end(bytes: &[u8]) -> Option<(usize, usize)> {
    for i in 0..bytes.len().saturating_sub(3) {
        if &bytes[i..i + 4] == b"\r\n\r\n" {
            return Some((i, i + 4));
        }
    }
    for i in 0..bytes.len().saturating_sub(1) {
        if &bytes[i..i + 2] == b"\n\n" {
            return Some((i, i + 2));
        }
    }
    None
}

const DEFAULT_MAX_BODY_BYTES: usize = 16 * 1024 * 1024; // 16 MiB

fn configured_max_body_bytes() -> usize {
    std::env::var("KOD_HTTP_MAX_BODY_BYTES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(DEFAULT_MAX_BODY_BYTES)
}

struct RequestGuard(Arc<crate::runtime_state::RuntimeTuner>);

impl Drop for RequestGuard {
    fn drop(&mut self) {
        self.0.supervisor.record_request_end();
    }
}

fn is_valid_http_token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| {
            matches!(
                b,
                b'!' | b'#'
                    | b'$'
                    | b'%'
                    | b'&'
                    | b'\''
                    | b'*'
                    | b'+'
                    | b'-'
                    | b'.'
                    | b'^'
                    | b'_'
                    | b'`'
                    | b'|'
                    | b'~'
                    | b'0'..=b'9'
                    | b'A'..=b'Z'
                    | b'a'..=b'z'
            )
        })
}

fn is_valid_http_header_value(s: &str) -> bool {
    s.bytes().all(|b| b == b'\t' || (b >= 0x20 && b != 0x7f))
}

fn is_valid_http_request_target(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b > 0x20 && b != 0x7f)
}

async fn send_http_error<S: AsyncWriteExt + Unpin>(socket: &mut S, status: u16, reason: &str) {
    let wire = format!(
        "HTTP/1.1 {} {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        status, reason
    );
    let _ = socket.write_all(wire.as_bytes()).await;
    let _ = socket.flush().await;
    let _ = socket.shutdown().await;
}

const DEFAULT_HEADER_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_KEEP_ALIVE_TIMEOUT: Duration = Duration::from_secs(5);
const DEFAULT_BODY_READ_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_CLIENT_READ_TIMEOUT: Duration = Duration::from_secs(30);
const DEFAULT_MAX_CLIENT_RESPONSE_BYTES: usize = 64 * 1024 * 1024; // 64 MiB

async fn handle_connection<S: AsyncReadExt + AsyncWriteExt + Unpin>(
    runtime_id: crate::runtime_state::RuntimeId,
    server_id: u64,
    socket: &mut S,
    peer_addr: Option<SocketAddr>,
) {
    handle_connection_with_limits(
        runtime_id,
        server_id,
        socket,
        peer_addr,
        configured_max_body_bytes(),
        DEFAULT_HEADER_TIMEOUT,
    )
    .await;
}

#[cfg(test)]
async fn handle_connection_with_limit<S: AsyncReadExt + AsyncWriteExt + Unpin>(
    runtime_id: crate::runtime_state::RuntimeId,
    server_id: u64,
    socket: &mut S,
    peer_addr: Option<SocketAddr>,
    max_body_bytes: usize,
) {
    handle_connection_with_limits(
        runtime_id,
        server_id,
        socket,
        peer_addr,
        max_body_bytes,
        DEFAULT_HEADER_TIMEOUT,
    )
    .await;
}

fn compact_buffer(buf: &mut [u8], len: &mut usize, consumed: usize) {
    let rem = len.saturating_sub(consumed);
    if rem > 0 {
        buf.copy_within(consumed..*len, 0);
    }
    *len = rem;
}

async fn handle_connection_with_limits<S: AsyncReadExt + AsyncWriteExt + Unpin>(
    runtime_id: crate::runtime_state::RuntimeId,
    server_id: u64,
    socket: &mut S,
    peer_addr: Option<SocketAddr>,
    max_body_bytes: usize,
    header_timeout: Duration,
) {
    let tuner = crate::runtime_state::runtime_tuner(runtime_id);
    let mut buf = vec![0u8; 8192];
    let mut buffered_len = 0usize;

    for req_index in 0u64.. {
        let mut header_end = find_header_end(&buf[..buffered_len]);
        if header_end.is_none() {
            let idle_timeout = if req_index == 0 || buffered_len > 0 {
                header_timeout
            } else {
                DEFAULT_KEEP_ALIVE_TIMEOUT
            };
            let header_read_res = tokio::time::timeout(idle_timeout, async {
                while buffered_len < buf.len() {
                    match socket.read(&mut buf[buffered_len..]).await {
                        Ok(0) => return Ok(false),
                        Ok(n) => {
                            buffered_len += n;
                            if let Some(pos) = find_header_end(&buf[..buffered_len]) {
                                header_end = Some(pos);
                                return Ok(true);
                            }
                        }
                        Err(_) => return Ok(false),
                    }
                }
                Ok::<bool, ()>(true)
            })
            .await;

            match header_read_res {
                Err(_elapsed) => {
                    if buffered_len > 0 || req_index == 0 {
                        send_http_error(socket, 408, "Request Timeout").await;
                    } else {
                        let _ = socket.shutdown().await;
                    }
                    return;
                }
                Ok(Ok(false)) => {
                    let _ = socket.shutdown().await;
                    return;
                }
                Ok(Ok(true)) => {}
                Ok(Err(_)) => return,
            }
        }

        tuner.supervisor.record_request_start();
        let _guard = RequestGuard(Arc::clone(&tuner));

        // Check load shedder against this runtime's moving-average lag when auto-tuner is enabled
        if tuner.enabled {
            let metrics = tuner.supervisor.metrics();
            if tuner
                .load_shedder
                .should_shed(Duration::from_secs_f64(metrics.event_loop_lag_ms / 1000.0))
            {
                tuner.supervisor.record_request_shed();
                let body = "Service Overloaded (KodKodJS Load Shedding)\n";
                let wire = format!(
                    "HTTP/1.1 503 Service Unavailable\r\nContent-Type: text/plain\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(wire.as_bytes()).await;
                let _ = socket.flush().await;
                let _ = socket.shutdown().await;
                return;
            }
        }

        let (header_bytes_len, body_start_offset) = match header_end {
            Some(pair) => pair,
            None => {
                if buffered_len >= buf.len() {
                    send_http_error(socket, 431, "Request Header Fields Too Large").await;
                }
                return;
            }
        };

        let header_str = match std::str::from_utf8(&buf[..header_bytes_len]) {
            Ok(s) => s,
            Err(_) => return,
        };

        let mut lines = header_str.lines();
        let req_line = match lines.next() {
            Some(l) => l,
            None => return,
        };

        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap_or("GET").to_string();
        let url = parts.next().unwrap_or("/").to_string();
        let http_version = parts.next().unwrap_or("HTTP/1.1");
        let is_http_1_0 = http_version.eq_ignore_ascii_case("HTTP/1.0");

        let mut headers: Vec<(String, String)> = Vec::with_capacity(8);
        let mut seen_content_length: Option<usize> = None;
        let mut is_chunked = false;
        let mut conn_close = false;
        let mut conn_keep_alive = false;

        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim().to_lowercase();
                let val = v.trim().to_string();
                if key == "content-length" {
                    if seen_content_length.is_some() {
                        send_http_error(socket, 400, "Bad Request").await;
                        return;
                    }
                    if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
                        send_http_error(socket, 400, "Bad Request").await;
                        return;
                    }
                    let Ok(len) = val.parse::<usize>() else {
                        send_http_error(socket, 413, "Payload Too Large").await;
                        return;
                    };
                    if len > max_body_bytes {
                        send_http_error(socket, 413, "Payload Too Large").await;
                        return;
                    }
                    seen_content_length = Some(len);
                } else if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked")
                {
                    is_chunked = true;
                } else if key == "connection" {
                    let lower_conn = val.to_ascii_lowercase();
                    if lower_conn.contains("close") {
                        conn_close = true;
                    } else if lower_conn.contains("keep-alive") {
                        conn_keep_alive = true;
                    }
                }
                headers.push((key, val));
            }
        }

        if is_chunked && seen_content_length.is_some() {
            send_http_error(socket, 400, "Bad Request").await;
            return;
        }

        let client_wants_close = conn_close || (is_http_1_0 && !conn_keep_alive);
        let content_length = seen_content_length.unwrap_or(0);
        let empty_body = !is_chunked && content_length == 0;

        let req_id = NEXT_REQ_ID.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        PENDING_RESPONSES.lock().unwrap().insert(req_id, tx);
        let abort_notify = std::sync::Arc::new(tokio::sync::Notify::new());
        PENDING_SOCKETS
            .lock()
            .unwrap()
            .insert(req_id, std::sync::Arc::clone(&abort_notify));

        let remote_addr = peer_addr.map(|a| a.ip().to_string());
        let remote_port = peer_addr.map(|a| a.port());
        let remote_family = peer_addr.map(|a| {
            if a.is_ipv6() {
                "IPv6".to_string()
            } else {
                "IPv4".to_string()
            }
        });

        INCOMING_REQUESTS.push(
            runtime_id,
            HttpServerEvent::Request {
                id: req_id,
                server_id,
                method,
                url,
                headers,
                remote_addr,
                remote_port,
                remote_family,
                no_body: empty_body,
            },
        );

        let push_body_chunk = |bytes: Vec<u8>| {
            if bytes.is_empty() {
                return;
            }
            let chunk_id = store_body_chunk(bytes);
            INCOMING_REQUESTS.push(
                runtime_id,
                HttpServerEvent::BodyChunk {
                    id: req_id,
                    chunk_id,
                },
            );
        };

        let mut body_ok = true;
        if empty_body {
            compact_buffer(&mut buf, &mut buffered_len, body_start_offset);
        } else if is_chunked {
            let mut pending_raw = buf[body_start_offset..buffered_len].to_vec();
            buffered_len = 0;
            let mut total_decoded = 0usize;
            let stream_res = tokio::time::timeout(DEFAULT_BODY_READ_TIMEOUT, async {
                loop {
                    // Find chunk-size line CRLF
                    let line_end = loop {
                        if let Some(pos) = pending_raw.windows(2).position(|w| w == b"\r\n") {
                            break pos;
                        }
                        if pending_raw.len() > 4096 {
                            return Err((400u16, "Bad Request"));
                        }
                        let mut tmp = [0u8; 4096];
                        tokio::select! {
                            _ = abort_notify.notified() => return Err((0u16, "Aborted")),
                            res = socket.read(&mut tmp) => match res {
                                Ok(0) | Err(_) => return Err((400u16, "Bad Request")),
                                Ok(n) => pending_raw.extend_from_slice(&tmp[..n]),
                            }
                        }
                    };
                    let size_str = std::str::from_utf8(&pending_raw[..line_end])
                        .map_err(|_| (400u16, "Bad Request"))?;
                    let size_hex = size_str.split(';').next().unwrap_or("").trim();
                    if size_hex.is_empty() || !size_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return Err((400u16, "Bad Request"));
                    }
                    let chunk_len = usize::from_str_radix(size_hex, 16)
                        .map_err(|_| (413u16, "Payload Too Large"))?;
                    let next_total = total_decoded
                        .checked_add(chunk_len)
                        .ok_or((413u16, "Payload Too Large"))?;
                    if next_total > max_body_bytes {
                        return Err((413u16, "Payload Too Large"));
                    }
                    pending_raw.drain(..line_end + 2);
                    if chunk_len == 0 {
                        while pending_raw.len() < 2 {
                            let mut tmp = [0u8; 1024];
                            tokio::select! {
                                _ = abort_notify.notified() => return Err((0u16, "Aborted")),
                                res = socket.read(&mut tmp) => match res {
                                    Ok(0) => break,
                                    Ok(n) => pending_raw.extend_from_slice(&tmp[..n]),
                                    Err(_) => break,
                                }
                            }
                        }
                        if pending_raw.starts_with(b"\r\n") {
                            pending_raw.drain(..2);
                        }
                        return Ok(());
                    }
                    total_decoded = next_total;
                    let mut rem = chunk_len;
                    while rem > 0 {
                        if !pending_raw.is_empty() {
                            let take = rem.min(pending_raw.len());
                            let out: Vec<u8> = pending_raw.drain(..take).collect();
                            push_body_chunk(out);
                            rem -= take;
                        } else {
                            let mut tmp = [0u8; 8192];
                            tokio::select! {
                                _ = abort_notify.notified() => return Err((0u16, "Aborted")),
                                res = socket.read(&mut tmp) => match res {
                                    Ok(0) | Err(_) => return Err((400u16, "Bad Request")),
                                    Ok(n) => {
                                        let take = rem.min(n);
                                        push_body_chunk(tmp[..take].to_vec());
                                        if n > take {
                                            pending_raw.extend_from_slice(&tmp[take..n]);
                                        }
                                        rem -= take;
                                    }
                                }
                            }
                        }
                    }
                    while pending_raw.len() < 2 {
                        let mut tmp = [0u8; 1024];
                        tokio::select! {
                            _ = abort_notify.notified() => return Err((0u16, "Aborted")),
                            res = socket.read(&mut tmp) => match res {
                                Ok(0) | Err(_) => return Err((400u16, "Bad Request")),
                                Ok(n) => pending_raw.extend_from_slice(&tmp[..n]),
                            }
                        }
                    }
                    if &pending_raw[..2] != b"\r\n" {
                        return Err((400u16, "Bad Request"));
                    }
                    pending_raw.drain(..2);
                }
            })
            .await;
            match stream_res {
                Ok(Ok(())) => {
                    if !pending_raw.is_empty() && pending_raw.len() <= buf.len() {
                        buffered_len = pending_raw.len();
                        buf[..buffered_len].copy_from_slice(&pending_raw);
                    }
                }
                Ok(Err((0, _))) => {
                    body_ok = false;
                }
                Ok(Err((code, reason))) => {
                    send_http_error(socket, code, reason).await;
                    body_ok = false;
                }
                Err(_) => {
                    send_http_error(socket, 408, "Request Timeout").await;
                    body_ok = false;
                }
            }
        } else {
            let available = buffered_len.saturating_sub(body_start_offset);
            let take = content_length.min(available);
            if take > 0 {
                push_body_chunk(buf[body_start_offset..body_start_offset + take].to_vec());
            }
            compact_buffer(&mut buf, &mut buffered_len, body_start_offset + take);
            let mut streamed = take;
            if streamed < content_length {
                let body_read_res = tokio::time::timeout(DEFAULT_BODY_READ_TIMEOUT, async {
                    while streamed < content_length {
                        let remaining = content_length - streamed;
                        let mut chunk = [0u8; 8192];
                        let to_read = remaining.min(chunk.len());
                        tokio::select! {
                            _ = abort_notify.notified() => return false,
                            res = socket.read(&mut chunk[..to_read]) => match res {
                                Ok(0) | Err(_) => return false,
                                Ok(n) => {
                                    streamed += n;
                                    push_body_chunk(chunk[..n].to_vec());
                                }
                            }
                        }
                    }
                    true
                })
                .await;
                match body_read_res {
                    Ok(true) => {}
                    Ok(false) => {
                        body_ok = false;
                    }
                    Err(_) => {
                        send_http_error(socket, 408, "Request Timeout").await;
                        body_ok = false;
                    }
                }
            }
        }

        if !body_ok {
            PENDING_RESPONSES.lock().unwrap().remove(&req_id);
            PENDING_SOCKETS.lock().unwrap().remove(&req_id);
            INCOMING_REQUESTS.push(runtime_id, HttpServerEvent::Aborted { id: req_id });
            let _ = socket.shutdown().await;
            return;
        }

        if !empty_body {
            INCOMING_REQUESTS.push(runtime_id, HttpServerEvent::BodyEnd { id: req_id });
        }

        let resp_opt = tokio::select! {
            _ = abort_notify.notified() => None,
            res = rx => res.ok(),
        };
        PENDING_SOCKETS.lock().unwrap().remove(&req_id);

        let Some(resp) = resp_opt else {
            let _ = socket.shutdown().await;
            return;
        };

        let reason = ::http::StatusCode::from_u16(resp.status)
            .ok()
            .and_then(|s| s.canonical_reason())
            .unwrap_or("Unknown");

        let mut has_content_length = false;
        let mut has_connection = false;
        let mut server_wants_close = false;

        for (k, v) in &resp.headers {
            if !is_valid_http_token(k) || !is_valid_http_header_value(v) {
                send_http_error(socket, 500, "Internal Server Error").await;
                return;
            }
            if k.eq_ignore_ascii_case("content-length") {
                has_content_length = true;
            } else if k.eq_ignore_ascii_case("connection") {
                has_connection = true;
                if v.to_ascii_lowercase().contains("close") {
                    server_wants_close = true;
                }
            }
        }

        let server_active = SERVER_SHUTDOWNS.lock().unwrap().contains_key(&server_id);
        let keep_alive = !client_wants_close && !server_wants_close && server_active;

        let mut out = Vec::with_capacity(256 + resp.body.len());
        {
            use std::io::Write;
            let _ = write!(&mut out, "HTTP/1.1 {} {}\r\n", resp.status, reason);
            for (k, v) in &resp.headers {
                let _ = write!(&mut out, "{}: {}\r\n", k, v);
            }
            if !has_content_length {
                let _ = write!(&mut out, "Content-Length: {}\r\n", resp.body.len());
            }
            if !has_connection {
                let conn_val = if keep_alive { "keep-alive" } else { "close" };
                let _ = write!(&mut out, "Connection: {}\r\n", conn_val);
            }
            out.extend_from_slice(b"\r\n");
            out.extend_from_slice(&resp.body);
        }

        if socket.write_all(&out).await.is_err() || socket.flush().await.is_err() {
            let _ = socket.shutdown().await;
            return;
        }

        if !keep_alive {
            let _ = socket.shutdown().await;
            return;
        }
    }
}

pub fn poll_requests() -> String {
    INCOMING_REQUESTS.drain_json(crate::runtime_state::current_runtime_id())
}

pub fn store_body_chunk(bytes: Vec<u8>) -> u64 {
    let chunk_id = NEXT_CHUNK_ID.fetch_add(1, Ordering::SeqCst);
    HTTP_BODY_CHUNKS.lock().unwrap().insert(chunk_id, bytes);
    chunk_id
}

pub fn take_body_bytes(chunk_id: u64) -> Option<Vec<u8>> {
    HTTP_BODY_CHUNKS.lock().unwrap().remove(&chunk_id)
}

pub fn destroy_request_socket(req_id: u64) -> bool {
    PENDING_RESPONSES.lock().unwrap().remove(&req_id);
    if let Some(notify) = PENDING_SOCKETS.lock().unwrap().remove(&req_id) {
        notify.notify_waiters();
        true
    } else {
        false
    }
}

pub fn send_response(
    req_id: u64,
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
) -> bool {
    if headers
        .iter()
        .any(|(k, v)| !is_valid_http_token(k) || !is_valid_http_header_value(v))
    {
        return false;
    }
    if let Some(tx) = PENDING_RESPONSES.lock().unwrap().remove(&req_id) {
        let _ = tx.send(HttpResponseItem {
            status,
            headers,
            body,
        });
        true
    } else {
        false
    }
}

pub fn get_server_addr(server_id: u64) -> Option<SocketAddr> {
    SERVER_ADDRS.lock().unwrap().get(&server_id).copied()
}

pub fn stop_server(server_id: u64) {
    SERVER_ADDRS.lock().unwrap().remove(&server_id);
    let owner = SERVER_OWNERS.lock().unwrap().remove(&server_id);
    if crate::net_common::shutdown_server(&SERVER_SHUTDOWNS, server_id) {
        if let Some(runtime_id) = owner {
            ACTIVE_SERVERS.dec(runtime_id);
        }
    }
}

pub fn has_active_servers() -> bool {
    ACTIVE_SERVERS.get(crate::runtime_state::current_runtime_id()) > 0
}

pub(crate) fn cleanup_runtime(runtime_id: crate::runtime_state::RuntimeId) {
    INCOMING_REQUESTS.remove_runtime(runtime_id);
    CLIENT_RESPONSES.remove_runtime(runtime_id);
    ACTIVE_SERVERS.clear(runtime_id);
    ACTIVE_CLIENT_REQUESTS.clear(runtime_id);
    let owned: Vec<u64> = SERVER_OWNERS
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(&id, &owner)| (owner == runtime_id).then_some(id))
        .collect();
    for server_id in owned {
        stop_server(server_id);
    }
}

// ==========================================
// HTTP Client Implementation (fetch / request)
// ==========================================

pub fn send_client_request(
    id: u64,
    method: String,
    url_str: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    reject_unauthorized: bool,
) {
    let runtime_id = crate::runtime_state::current_runtime_id();
    ACTIVE_CLIENT_REQUESTS.inc(runtime_id);
    get_runtime().spawn(async move {
        let _guard =
            crate::runtime_state::ScopedCounterGuard::new(&ACTIVE_CLIENT_REQUESTS, runtime_id);
        let res =
            execute_client_request(&method, &url_str, headers, body, reject_unauthorized).await;
        let mut item = match res {
            Ok(resp) => resp,
            Err(err) => HttpClientResponseItem {
                id,
                status: 0,
                status_text: String::new(),
                headers: Vec::new(),
                body_chunk_id: None,
                error: Some(err),
            },
        };
        item.id = id;
        CLIENT_RESPONSES.push(runtime_id, item);
    });
}

#[derive(Clone, Debug)]
pub struct HttpClientBytesResponse {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

const MAX_HTTP_REDIRECTS: usize = 5;

fn parse_http_url(url_str: &str) -> Result<(bool, String, u16, String), String> {
    let (is_https, url_without_scheme) = if let Some(stripped) = url_str.strip_prefix("https://") {
        (true, stripped)
    } else if let Some(stripped) = url_str.strip_prefix("http://") {
        (false, stripped)
    } else {
        return Err("Only http:// and https:// URLs are supported by native client".to_string());
    };

    let (host_port, path) = match url_without_scheme.find('/') {
        Some(idx) => (&url_without_scheme[..idx], &url_without_scheme[idx..]),
        None => (url_without_scheme, "/"),
    };

    let default_port = if is_https { 443 } else { 80 };
    let (host, port) = match host_port.find(':') {
        Some(idx) => (
            &host_port[..idx],
            host_port[idx + 1..]
                .parse::<u16>()
                .map_err(|e| e.to_string())?,
        ),
        None => (host_port, default_port),
    };

    if host.is_empty() {
        return Err("Missing host in URL".to_string());
    }

    Ok((is_https, host.to_string(), port, path.to_string()))
}

fn resolve_redirect_url(current_url: &str, location: &str) -> Result<String, String> {
    let loc = location.trim();
    if loc.starts_with("https://") || loc.starts_with("http://") {
        return Ok(loc.to_string());
    }
    if loc.contains("://") {
        return Err(format!("Unsupported redirect URL scheme in '{}'", loc));
    }
    let (is_https, host, port, cur_path) = parse_http_url(current_url)?;
    let scheme = if is_https { "https" } else { "http" };
    let default_port = if is_https { 443 } else { 80 };
    if let Some(rest) = loc.strip_prefix("//") {
        return Ok(format!("{}://{}", scheme, rest));
    }
    let authority = if port == default_port {
        host
    } else {
        format!("{}:{}", host, port)
    };
    if loc.starts_with('/') {
        Ok(format!("{}://{}{}", scheme, authority, loc))
    } else {
        let base_dir = match cur_path.rfind('/') {
            Some(idx) => &cur_path[..=idx],
            None => "/",
        };
        Ok(format!("{}://{}{}{}", scheme, authority, base_dir, loc))
    }
}

fn apply_redirect_step(
    status: u16,
    current_url: &str,
    location: &str,
    method: &mut String,
    headers: &mut Vec<(String, String)>,
    body: &mut Option<Vec<u8>>,
) -> Result<String, String> {
    let next_url = resolve_redirect_url(current_url, location)?;
    let (cur_https, cur_host, cur_port, _) = parse_http_url(current_url)?;
    let (next_https, next_host, next_port, _) = parse_http_url(&next_url)?;

    if cur_https && !next_https {
        return Err(format!(
            "Refusing insecure HTTPS-to-HTTP redirect from '{}' to '{}'",
            current_url, next_url
        ));
    }

    let same_origin = cur_https == next_https
        && cur_host.eq_ignore_ascii_case(&next_host)
        && cur_port == next_port;
    if !same_origin {
        headers.retain(|(k, _)| {
            !k.eq_ignore_ascii_case("authorization")
                && !k.eq_ignore_ascii_case("cookie")
                && !k.eq_ignore_ascii_case("proxy-authorization")
        });
    }

    let should_rewrite_to_get = (status == 303 && !method.eq_ignore_ascii_case("HEAD"))
        || (matches!(status, 301 | 302) && method.eq_ignore_ascii_case("POST"));
    if should_rewrite_to_get {
        *method = "GET".to_string();
        *body = None;
        headers.retain(|(k, _)| {
            !k.eq_ignore_ascii_case("content-length")
                && !k.eq_ignore_ascii_case("content-type")
                && !k.eq_ignore_ascii_case("transfer-encoding")
        });
    }

    Ok(next_url)
}

pub async fn execute_client_request_bytes(
    method: &str,
    url_str: &str,
    mut custom_headers: Vec<(String, String)>,
    mut body: Option<Vec<u8>>,
    reject_unauthorized: bool,
) -> Result<HttpClientBytesResponse, String> {
    let mut current_url = url_str.to_string();
    let mut current_method = method.to_string();
    for _ in 0..=MAX_HTTP_REDIRECTS {
        let resp = execute_single_request_bytes(
            &current_method,
            &current_url,
            &custom_headers,
            &body,
            reject_unauthorized,
        )
        .await?;

        if matches!(resp.status, 301 | 302 | 303 | 307 | 308) {
            if let Some((_, location)) = resp
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("location"))
            {
                current_url = apply_redirect_step(
                    resp.status,
                    &current_url,
                    location,
                    &mut current_method,
                    &mut custom_headers,
                    &mut body,
                )?;
                continue;
            }
        }
        return Ok(resp);
    }
    Err(format!("Too many redirects fetching {}", url_str))
}

async fn execute_single_request_bytes(
    method: &str,
    url_str: &str,
    custom_headers: &[(String, String)],
    body: &Option<Vec<u8>>,
    reject_unauthorized: bool,
) -> Result<HttpClientBytesResponse, String> {
    let (is_https, host, port, path) = parse_http_url(url_str)?;

    let connect_host = if host == "localhost" {
        "127.0.0.1"
    } else {
        host.as_str()
    };
    let addr = format!("{}:{}", connect_host, port);
    let tcp_stream = tokio::net::TcpStream::connect(&addr)
        .await
        .map_err(|e| format!("Connect error {}: {}", addr, e))?;

    if is_https {
        let client_config = crate::tls::build_client_config(reject_unauthorized);
        let connector = tokio_rustls::TlsConnector::from(client_config);
        let server_name = crate::tls::parse_server_name(&host)?;
        let mut tls_stream = connector
            .connect(server_name, tcp_stream)
            .await
            .map_err(|e| format!("TLS handshake error {}: {}", addr, e))?;
        perform_http_exchange(&mut tls_stream, method, &host, &path, custom_headers, body).await
    } else {
        let mut tcp_stream = tcp_stream;
        perform_http_exchange(&mut tcp_stream, method, &host, &path, custom_headers, body).await
    }
}

async fn execute_client_request(
    method: &str,
    url_str: &str,
    custom_headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    reject_unauthorized: bool,
) -> Result<HttpClientResponseItem, String> {
    let resp =
        execute_client_request_bytes(method, url_str, custom_headers, body, reject_unauthorized)
            .await?;
    let body_chunk_id = if resp.body.is_empty() {
        None
    } else {
        Some(store_body_chunk(resp.body))
    };
    Ok(HttpClientResponseItem {
        id: 0,
        status: resp.status,
        status_text: resp.status_text,
        headers: resp.headers,
        body_chunk_id,
        error: None,
    })
}

async fn perform_http_exchange<S: AsyncReadExt + AsyncWriteExt + Unpin>(
    socket: &mut S,
    method: &str,
    host: &str,
    path: &str,
    custom_headers: &[(String, String)],
    body: &Option<Vec<u8>>,
) -> Result<HttpClientBytesResponse, String> {
    perform_http_exchange_with_limits(
        socket,
        method,
        host,
        path,
        custom_headers,
        body,
        DEFAULT_MAX_CLIENT_RESPONSE_BYTES,
        DEFAULT_CLIENT_READ_TIMEOUT,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn perform_http_exchange_with_limits<S: AsyncReadExt + AsyncWriteExt + Unpin>(
    socket: &mut S,
    method: &str,
    host: &str,
    path: &str,
    custom_headers: &[(String, String)],
    body: &Option<Vec<u8>>,
    max_resp_bytes: usize,
    read_timeout: Duration,
) -> Result<HttpClientBytesResponse, String> {
    if !is_valid_http_token(method) {
        return Err(format!(
            "ERR_INVALID_CHAR: Invalid HTTP method '{}'",
            method
        ));
    }
    if !is_valid_http_request_target(path) {
        return Err("ERR_INVALID_CHAR: Invalid characters in request path".to_string());
    }
    if !is_valid_http_request_target(host) {
        return Err("ERR_INVALID_CHAR: Invalid characters in Host header".to_string());
    }
    for (k, v) in custom_headers {
        if !is_valid_http_token(k) {
            return Err(format!(
                "ERR_INVALID_CHAR: Header name must be a valid HTTP token '{}'",
                k
            ));
        }
        if !is_valid_http_header_value(v) {
            return Err(format!(
                "ERR_INVALID_CHAR: Invalid character in header content for '{}'",
                k
            ));
        }
    }

    let mut req_wire = format!(
        concat!(
            "{} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: KodKodJS/",
            env!("CARGO_PKG_VERSION"),
            "\r\nConnection: close\r\n"
        ),
        method, path, host
    );

    for (k, v) in custom_headers {
        req_wire.push_str(&format!("{}: {}\r\n", k, v));
    }

    let req_bytes = if let Some(ref b) = body {
        if !custom_headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        {
            req_wire.push_str(&format!("Content-Length: {}\r\n", b.len()));
        }
        req_wire.push_str("\r\n");
        let mut bytes = req_wire.into_bytes();
        bytes.extend_from_slice(b);
        bytes
    } else {
        req_wire.push_str("\r\n");
        req_wire.into_bytes()
    };

    socket
        .write_all(&req_bytes)
        .await
        .map_err(|e| format!("Write error: {}", e))?;
    socket
        .flush()
        .await
        .map_err(|e| format!("Flush error: {}", e))?;

    let mut buf = Vec::with_capacity(8192);
    let mut tmp = [0u8; 4096];
    let read_res = tokio::time::timeout(read_timeout, async {
        loop {
            match socket.read(&mut tmp).await {
                Ok(0) => break Ok(()),
                Ok(n) => {
                    let next_len = buf
                        .len()
                        .checked_add(n)
                        .ok_or_else(|| "HTTP response size overflow".to_string())?;
                    if next_len > max_resp_bytes {
                        return Err(format!(
                            "HTTP response exceeds maximum allowed size ({} bytes)",
                            max_resp_bytes
                        ));
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::UnexpectedEof
                        && find_header_end(&buf).is_some() =>
                {
                    break Ok(());
                }
                Err(e) => break Err(format!("Read error: {}", e)),
            }
        }
    })
    .await;
    match read_res {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(e),
        Err(_) => return Err("HTTP client response read timed out".to_string()),
    }

    let (header_len, body_start) = find_header_end(&buf)
        .ok_or_else(|| "Malformed HTTP response: no header end delimiter".to_string())?;

    let header_str = std::str::from_utf8(&buf[..header_len])
        .map_err(|_| "Invalid UTF-8 in HTTP response headers".to_string())?;

    let mut lines = header_str.lines();
    let status_line = lines.next().unwrap_or("HTTP/1.1 200 OK");
    let mut status_parts = status_line.split_whitespace();
    let _version = status_parts.next().unwrap_or("HTTP/1.1");
    let status_code = status_parts
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(200);
    let status_text = status_parts.collect::<Vec<_>>().join(" ");

    let mut resp_headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            resp_headers.push((k.trim().to_lowercase(), v.trim().to_string()));
        }
    }

    let raw_body = &buf[body_start..];
    let body_bytes = if resp_headers
        .iter()
        .any(|(k, v)| k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked"))
    {
        decode_chunked_bytes(raw_body)?
    } else {
        raw_body.to_vec()
    };

    Ok(HttpClientBytesResponse {
        status: status_code,
        status_text,
        headers: resp_headers,
        body: body_bytes,
    })
}

const DEFAULT_MAX_CHUNKED_BODY_BYTES: usize = 64 * 1024 * 1024; // 64 MiB

fn decode_chunked_bytes(raw: &[u8]) -> Result<Vec<u8>, String> {
    decode_chunked_bytes_with_limit(raw, DEFAULT_MAX_CHUNKED_BODY_BYTES)
}

fn decode_chunked_bytes_with_limit(raw: &[u8], max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut saw_terminator = false;

    while pos < raw.len() {
        let rel_end = raw[pos..]
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| "Malformed chunked encoding: missing chunk size CRLF".to_string())?;
        let size_str = std::str::from_utf8(&raw[pos..pos + rel_end])
            .map_err(|_| "Malformed chunked encoding: non-UTF-8 chunk size".to_string())?;
        let size_hex = size_str.split(';').next().unwrap_or("").trim();
        if size_hex.is_empty() || !size_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!(
                "Malformed chunked encoding: invalid chunk size '{}'",
                size_hex
            ));
        }
        let chunk_len = usize::from_str_radix(size_hex, 16)
            .map_err(|_| "Malformed chunked encoding: chunk size overflow".to_string())?;

        pos = pos
            .checked_add(rel_end + 2)
            .ok_or_else(|| "Malformed chunked encoding: position overflow".to_string())?;

        if chunk_len == 0 {
            saw_terminator = true;
            break;
        }

        let new_total = out
            .len()
            .checked_add(chunk_len)
            .ok_or_else(|| "Chunked response body size overflow".to_string())?;
        if new_total > max_bytes {
            return Err(format!(
                "Chunked response body exceeds maximum size ({} bytes)",
                max_bytes
            ));
        }

        let end = pos
            .checked_add(chunk_len)
            .ok_or_else(|| "Malformed chunked encoding: chunk end overflow".to_string())?;
        let next_pos = end
            .checked_add(2)
            .ok_or_else(|| "Malformed chunked encoding: chunk trailer overflow".to_string())?;
        if next_pos > raw.len() {
            return Err("Malformed chunked encoding: truncated chunk body".to_string());
        }
        if &raw[end..next_pos] != b"\r\n" {
            return Err("Malformed chunked encoding: missing CRLF after chunk".to_string());
        }

        out.extend_from_slice(&raw[pos..end]);
        pos = next_pos;
    }

    if !saw_terminator {
        return Err("Malformed chunked encoding: missing terminating 0-length chunk".to_string());
    }
    Ok(out)
}

pub fn poll_client_responses() -> String {
    CLIENT_RESPONSES.drain_json(crate::runtime_state::current_runtime_id())
}

pub fn has_active_client_requests() -> bool {
    ACTIVE_CLIENT_REQUESTS.get(crate::runtime_state::current_runtime_id()) > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn run_raw_request(raw_req: &[u8]) -> String {
        let rt_id = crate::runtime_state::current_runtime_id();
        let (mut client, mut server) = tokio::io::duplex(65536);
        let req_bytes = raw_req.to_vec();
        let server_task = tokio::spawn(async move {
            handle_connection(rt_id, 999_999, &mut server, None).await;
        });
        client.write_all(&req_bytes).await.unwrap();
        client.shutdown().await.unwrap();
        let mut resp_buf = Vec::new();
        let _ = tokio::time::timeout(
            Duration::from_millis(200),
            client.read_to_end(&mut resp_buf),
        )
        .await;
        server_task.abort();
        // Clean up any leaked test entries if handle_connection accepted the request
        let mut drop_ids = std::collections::HashSet::new();
        INCOMING_REQUESTS.with_vec(rt_id, |reqs| {
            for ev in reqs.iter() {
                if let HttpServerEvent::Request { id, server_id, .. } = ev {
                    if *server_id == 999_999 {
                        drop_ids.insert(*id);
                    }
                }
            }
        });
        INCOMING_REQUESTS.retain_vec(rt_id, |ev| match ev {
            HttpServerEvent::Request { id, .. }
            | HttpServerEvent::BodyChunk { id, .. }
            | HttpServerEvent::BodyEnd { id }
            | HttpServerEvent::Aborted { id } => !drop_ids.contains(id),
        });
        String::from_utf8_lossy(&resp_buf).into_owned()
    }

    #[tokio::test]
    async fn rejects_oversized_content_length_with_413() {
        let req = b"POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: 16777217\r\n\r\n";
        let resp = run_raw_request(req).await;
        assert!(
            resp.starts_with("HTTP/1.1 413"),
            "expected 413 Payload Too Large, got: {:?}",
            resp
        );
    }

    #[tokio::test]
    async fn rejects_duplicate_content_length_with_400() {
        let req = b"POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\nContent-Length: 10\r\n\r\nhello";
        let resp = run_raw_request(req).await;
        assert!(
            resp.starts_with("HTTP/1.1 400"),
            "expected 400 Bad Request, got: {:?}",
            resp
        );
    }

    #[tokio::test]
    async fn rejects_invalid_content_length_with_400() {
        for bad in [b"abc".as_slice(), b"-1".as_slice(), b"".as_slice()] {
            let mut req = b"POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: ".to_vec();
            req.extend_from_slice(bad);
            req.extend_from_slice(b"\r\n\r\n");
            let resp = run_raw_request(&req).await;
            assert!(
                resp.starts_with("HTTP/1.1 400"),
                "expected 400 Bad Request for {:?}, got: {:?}",
                String::from_utf8_lossy(bad),
                resp
            );
        }
    }

    #[tokio::test]
    async fn enforces_custom_body_limit_and_accepts_valid_body() {
        let rt_id = crate::runtime_state::current_runtime_id();
        let (mut client, mut server) = tokio::io::duplex(65536);
        let server_task = tokio::spawn(async move {
            handle_connection_with_limit(rt_id, 999_998, &mut server, None, 4).await;
        });
        client
            .write_all(b"POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\n\r\nhello")
            .await
            .unwrap();
        client.shutdown().await.unwrap();
        let mut resp_buf = Vec::new();
        client.read_to_end(&mut resp_buf).await.unwrap();
        server_task.await.unwrap();
        let resp = String::from_utf8_lossy(&resp_buf);
        assert!(resp.starts_with("HTTP/1.1 413"), "got: {:?}", resp);

        let (mut client2, mut server2) = tokio::io::duplex(65536);
        let peer: SocketAddr = "203.0.113.42:51234".parse().unwrap();
        let server_task2 = tokio::spawn(async move {
            handle_connection_with_limit(rt_id, 999_997, &mut server2, Some(peer), 16).await;
        });
        client2
            .write_all(b"POST /ok HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\n\r\nhello")
            .await
            .unwrap();
        client2.shutdown().await.unwrap();

        let mut matched_id = None;
        let mut body_bytes = Vec::new();
        let mut body_ended = false;
        for _ in 0..40 {
            let drained = INCOMING_REQUESTS.drain_matching(
                rt_id,
                |ev| match ev {
                    HttpServerEvent::Request { server_id, .. } => *server_id == 999_997,
                    HttpServerEvent::BodyChunk { id, .. }
                    | HttpServerEvent::BodyEnd { id }
                    | HttpServerEvent::Aborted { id } => matched_id == Some(*id),
                },
                |ev| ev,
            );
            for ev in drained {
                match ev {
                    HttpServerEvent::Request {
                        id,
                        remote_addr,
                        remote_port,
                        remote_family,
                        ..
                    } => {
                        assert_eq!(remote_addr.as_deref(), Some("203.0.113.42"));
                        assert_eq!(remote_port, Some(51234));
                        assert_eq!(remote_family.as_deref(), Some("IPv4"));
                        matched_id = Some(id);
                    }
                    HttpServerEvent::BodyChunk { chunk_id, .. } => {
                        if let Some(bytes) = take_body_bytes(chunk_id) {
                            body_bytes.extend_from_slice(&bytes);
                        }
                    }
                    HttpServerEvent::BodyEnd { .. } => {
                        body_ended = true;
                    }
                    HttpServerEvent::Aborted { .. } => {
                        panic!("unexpected request abort");
                    }
                }
            }
            if matched_id.is_some() && body_ended {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(body_ended, "body should have ended");
        assert_eq!(body_bytes, b"hello");
        let req_id = matched_id.expect("request should have been queued");
        assert!(send_response(req_id, 200, Vec::new(), b"ok".to_vec()));

        let mut resp_buf2 = Vec::new();
        client2.read_to_end(&mut resp_buf2).await.unwrap();
        server_task2.await.unwrap();
        let resp2 = String::from_utf8_lossy(&resp_buf2);
        assert!(resp2.starts_with("HTTP/1.1 200 OK"), "got: {:?}", resp2);
    }

    #[tokio::test]
    async fn chunked_overflow_and_truncation_return_error_without_panic() {
        let (mut client, mut server) = tokio::io::duplex(4096);
        let server_task = tokio::spawn(async move {
            let mut req_buf = [0u8; 512];
            let _ = server.read(&mut req_buf).await;
            let _ = server
                .write_all(
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\nhello\r\n0\r\n\r\n",
                )
                .await;
            let _ = server.shutdown().await;
        });

        let res = perform_http_exchange(&mut client, "GET", "localhost", "/", &[], &None).await;
        server_task.await.unwrap();
        assert!(
            res.is_err(),
            "overflowing chunk size must return Err, got: {:?}",
            res
        );
    }

    #[test]
    fn decode_chunked_bytes_validates_bounds_and_terminators() {
        assert_eq!(
            decode_chunked_bytes(b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n").unwrap(),
            b"hello world"
        );
        assert!(decode_chunked_bytes(b"ffffffffffffffff\r\nhello\r\n0\r\n\r\n").is_err());
        assert!(decode_chunked_bytes(b"5\r\nhello").is_err());
        assert!(decode_chunked_bytes(b"5\r\nhello\r\n").is_err());
        assert!(decode_chunked_bytes_with_limit(b"5\r\nhello\r\n0\r\n\r\n", 4).is_err());
    }

    #[test]
    fn client_request_guard_decrements_on_drop() {
        let rt_id = crate::runtime_state::current_runtime_id();
        let before = ACTIVE_CLIENT_REQUESTS.get(rt_id);
        ACTIVE_CLIENT_REQUESTS.inc(rt_id);
        let res = std::panic::catch_unwind(|| {
            let _guard =
                crate::runtime_state::ScopedCounterGuard::new(&ACTIVE_CLIENT_REQUESTS, rt_id);
            panic!("simulated panic");
        });
        assert!(res.is_err());
        assert_eq!(ACTIVE_CLIENT_REQUESTS.get(rt_id), before);
    }

    #[tokio::test]
    async fn client_rejects_crlf_and_nul_in_method_path_and_headers() {
        let (mut client, _server) = tokio::io::duplex(4096);
        let bad_hdrs = vec![("X-Test".to_string(), "ok\r\nInjected: yes".to_string())];
        assert!(
            perform_http_exchange(&mut client, "GET", "localhost", "/", &bad_hdrs, &None)
                .await
                .is_err(),
            "CRLF in header value must be rejected"
        );

        let bad_name = vec![("X-Bad\r\nName".to_string(), "ok".to_string())];
        assert!(
            perform_http_exchange(&mut client, "GET", "localhost", "/", &bad_name, &None)
                .await
                .is_err(),
            "CRLF in header name must be rejected"
        );

        assert!(
            perform_http_exchange(
                &mut client,
                "GET / HTTP/1.1\r\nX: y\r\n\r\n",
                "localhost",
                "/",
                &[],
                &None
            )
            .await
            .is_err(),
            "CRLF/space in method must be rejected"
        );

        assert!(
            tokio::time::timeout(
                Duration::from_millis(200),
                perform_http_exchange(
                    &mut client,
                    "GET",
                    "localhost",
                    "/ok\r\nEvil: 1",
                    &[],
                    &None
                )
            )
            .await
            .expect("should reject before reading")
            .is_err(),
            "CRLF in path must be rejected"
        );

        let nul_hdr = vec![("X-Nul".to_string(), "a\0b".to_string())];
        assert!(
            perform_http_exchange(&mut client, "GET", "localhost", "/", &nul_hdr, &None)
                .await
                .is_err(),
            "NUL in header value must be rejected"
        );
    }

    #[test]
    fn js_server_response_rejects_header_injection_with_err_invalid_char() {
        let mut rt = crate::Runtime::new(crate::RuntimeConfig::default()).expect("Runtime::new");
        let script = r#"
            const http = require('node:http');
            const res = new http.ServerResponse(1);
            let caughtVal = null;
            let caughtName = null;
            try {
                res.setHeader('X-Test', 'ok\r\nInjected: 1');
            } catch (e) {
                caughtVal = e.code;
            }
            try {
                res.setHeader('X-Bad\r\nName', 'ok');
            } catch (e) {
                caughtName = e.code;
            }
            module.exports = (caughtVal === 'ERR_INVALID_CHAR' && caughtName === 'ERR_INVALID_CHAR');
        "#;
        let out = rt
            .execute_script(script, "test_header_injection.js")
            .expect("script should execute");
        assert!(matches!(out, crate::JsResult::Boolean(true)));
    }

    #[tokio::test]
    async fn redirect_strips_sensitive_headers_cross_origin_and_downgrades_post_to_get() {
        let listener_b = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port_b = listener_b.local_addr().unwrap().port();
        let listener_a = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port_a = listener_a.local_addr().unwrap().port();

        let captured_b = std::sync::Arc::new(Mutex::new(String::new()));
        let captured_b_clone = captured_b.clone();

        let srv_a = tokio::spawn(async move {
            let (mut sock, _) = listener_a.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = sock.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{}/final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                port_b
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        });

        let srv_b = tokio::spawn(async move {
            let (mut sock, _) = listener_b.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            *captured_b_clone.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).into_owned();
            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        });

        let headers = vec![
            ("Authorization".to_string(), "Bearer secret".to_string()),
            ("Cookie".to_string(), "sid=123".to_string()),
            ("X-Custom".to_string(), "keep".to_string()),
        ];

        let url_a = format!("http://127.0.0.1:{}/start", port_a);
        let resp = execute_client_request_bytes(
            "POST",
            &url_a,
            headers,
            Some(b"secret-body".to_vec()),
            true,
        )
        .await
        .expect("redirected request should succeed");
        assert_eq!(resp.status, 200);
        srv_a.await.unwrap();
        srv_b.await.unwrap();

        let raw_b = captured_b.lock().unwrap().clone();
        assert!(
            raw_b.starts_with("GET /final HTTP/1.1\r\n"),
            "302 POST redirect must become GET, got:\n{}",
            raw_b
        );
        let lower = raw_b.to_ascii_lowercase();
        assert!(
            !lower.contains("authorization:"),
            "cross-origin redirect leaked Authorization:\n{}",
            raw_b
        );
        assert!(
            !lower.contains("cookie:"),
            "cross-origin redirect leaked Cookie:\n{}",
            raw_b
        );
        assert!(
            !raw_b.contains("secret-body"),
            "GET redirect must drop request body:\n{}",
            raw_b
        );
        assert!(lower.contains("x-custom: keep"));
    }

    #[test]
    fn redirect_policy_blocks_https_downgrade_and_preserves_307_and_same_origin() {
        let mut method = "POST".to_string();
        let mut hdrs = vec![
            ("Authorization".to_string(), "Bearer tok".to_string()),
            ("Cookie".to_string(), "a=b".to_string()),
        ];
        let mut body = Some(b"payload".to_vec());

        // HTTPS -> HTTP downgrade must be rejected
        let err = apply_redirect_step(
            302,
            "https://example.com/login",
            "http://example.com/next",
            &mut method,
            &mut hdrs,
            &mut body,
        );
        assert!(err.is_err());

        // Same-origin 307 preserves method, body, and credentials
        let next = apply_redirect_step(
            307,
            "https://example.com/a",
            "/b",
            &mut method,
            &mut hdrs,
            &mut body,
        )
        .unwrap();
        assert_eq!(next, "https://example.com/b");
        assert_eq!(method, "POST");
        assert_eq!(body.as_deref(), Some(b"payload".as_slice()));
        assert!(hdrs.iter().any(|(k, _)| k == "Authorization"));
        assert!(hdrs.iter().any(|(k, _)| k == "Cookie"));

        // 303 rewrites PUT -> GET and drops body
        let mut put_method = "PUT".to_string();
        let mut put_body = Some(b"data".to_vec());
        let _ = apply_redirect_step(
            303,
            "https://example.com/b",
            "https://example.com/done",
            &mut put_method,
            &mut hdrs,
            &mut put_body,
        )
        .unwrap();
        assert_eq!(put_method, "GET");
        assert!(put_body.is_none());
    }

    #[test]
    fn js_http_server_populates_real_peer_address_instead_of_hardcoded_loopback() {
        let mut rt = crate::Runtime::new(crate::RuntimeConfig::default()).expect("Runtime::new");
        let script = r#"
            const http = require('node:http');
            let captured = null;
            const srv = http.createServer((req, res) => {
                captured = {
                    addr: req.socket.remoteAddress,
                    port: req.socket.remotePort,
                    family: req.socket.remoteFamily,
                };
            });
            srv._handleRequest({
                id: 999,
                method: 'GET',
                url: '/',
                headers: {},
                body: '',
                remote_addr: '203.0.113.5',
                remote_port: 44444,
                remote_family: 'IPv4',
            });
            module.exports = (
                captured !== null &&
                captured.addr === '203.0.113.5' &&
                captured.port === 44444 &&
                captured.family === 'IPv4'
            );
        "#;
        let out = rt
            .execute_script(script, "test_peer_addr.js")
            .expect("script should execute");
        assert!(matches!(out, crate::JsResult::Boolean(true)));
    }

    #[tokio::test]
    async fn rejects_oversized_headers_with_431() {
        let mut req = b"GET / HTTP/1.1\r\nHost: localhost\r\nX-Huge: ".to_vec();
        req.extend(std::iter::repeat_n(b'a', 9000));
        req.extend_from_slice(b"\r\n\r\n");
        let resp = run_raw_request(&req).await;
        assert!(
            resp.starts_with("HTTP/1.1 431"),
            "expected 431 Request Header Fields Too Large, got: {:?}",
            resp
        );
    }

    #[tokio::test]
    async fn slowloris_header_timeout_returns_408() {
        let rt_id = crate::runtime_state::current_runtime_id();
        let (mut client, mut server) = tokio::io::duplex(4096);
        let server_task = tokio::spawn(async move {
            handle_connection_with_limits(
                rt_id,
                999_996,
                &mut server,
                None,
                DEFAULT_MAX_BODY_BYTES,
                Duration::from_millis(50),
            )
            .await;
        });
        // Send partial header without CRLFCRLF and leave socket open
        client
            .write_all(b"GET / HTTP/1.1\r\nHost: slow")
            .await
            .unwrap();
        let mut resp_buf = Vec::new();
        client.read_to_end(&mut resp_buf).await.unwrap();
        server_task.await.unwrap();
        let resp = String::from_utf8_lossy(&resp_buf);
        assert!(
            resp.starts_with("HTTP/1.1 408"),
            "expected 408, got: {:?}",
            resp
        );
    }

    #[tokio::test]
    async fn client_rejects_oversized_response_beyond_limit() {
        let (mut client, mut server) = tokio::io::duplex(4096);
        let server_task = tokio::spawn(async move {
            let mut req_buf = [0u8; 512];
            let _ = server.read(&mut req_buf).await;
            let _ = server
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n")
                .await;
            let _ = server.write_all(&[b'x'; 100]).await;
            let _ = server.shutdown().await;
        });
        let res = perform_http_exchange_with_limits(
            &mut client,
            "GET",
            "localhost",
            "/",
            &[],
            &None,
            64,
            Duration::from_secs(2),
        )
        .await;
        server_task.await.unwrap();
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("maximum allowed size"));
    }

    #[test]
    fn bind_reuseport_listener_binds_ephemeral_port() {
        let addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        let listener = bind_reuseport_listener(addr).unwrap();
        assert_ne!(listener.local_addr().unwrap().port(), 0);
    }

    #[tokio::test]
    async fn chunked_server_request_streams_binary_and_canonical_reason_multi_headers() {
        let rt_id = crate::runtime_state::current_runtime_id();
        let (mut client, mut server) = tokio::io::duplex(65536);
        let server_task = tokio::spawn(async move {
            handle_connection_with_limit(rt_id, 999_995, &mut server, None, 1024).await;
        });

        let mut req_bytes =
            b"POST /upload HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\nX-Dup: a\r\nX-Dup: b\r\n\r\n"
                .to_vec();
        req_bytes.extend_from_slice(b"4\r\n");
        req_bytes.extend_from_slice(&[0x00, 0xff, 0xfe, b'A']);
        req_bytes.extend_from_slice(b"\r\n3\r\n");
        req_bytes.extend_from_slice(&[0x01, 0x02, 0x80]);
        req_bytes.extend_from_slice(b"\r\n0\r\n\r\n");
        client.write_all(&req_bytes).await.unwrap();
        client.shutdown().await.unwrap();

        let mut matched_id = None;
        let mut req_headers = Vec::new();
        let mut streamed_body = Vec::new();
        let mut saw_end = false;
        for _ in 0..40 {
            let drained = INCOMING_REQUESTS.drain_matching(
                rt_id,
                |ev| match ev {
                    HttpServerEvent::Request { server_id, .. } => *server_id == 999_995,
                    HttpServerEvent::BodyChunk { id, .. }
                    | HttpServerEvent::BodyEnd { id }
                    | HttpServerEvent::Aborted { id } => matched_id == Some(*id),
                },
                |ev| ev,
            );
            for ev in drained {
                match ev {
                    HttpServerEvent::Request { id, headers, .. } => {
                        matched_id = Some(id);
                        req_headers = headers;
                    }
                    HttpServerEvent::BodyChunk { chunk_id, .. } => {
                        streamed_body
                            .extend_from_slice(&take_body_bytes(chunk_id).unwrap_or_default());
                    }
                    HttpServerEvent::BodyEnd { .. } => saw_end = true,
                    HttpServerEvent::Aborted { .. } => panic!("unexpected abort"),
                }
            }
            if matched_id.is_some() && saw_end {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(saw_end, "chunked server request must emit BodyEnd");
        assert_eq!(
            streamed_body,
            vec![0x00, 0xff, 0xfe, b'A', 0x01, 0x02, 0x80]
        );
        let dup_vals: Vec<&str> = req_headers
            .iter()
            .filter(|(k, _)| k == "x-dup")
            .map(|(_, v)| v.as_str())
            .collect();
        assert_eq!(dup_vals, vec!["a", "b"]);

        let req_id = matched_id.unwrap();
        let resp_headers = vec![
            ("Set-Cookie".to_string(), "a=1; Path=/".to_string()),
            ("Set-Cookie".to_string(), "b=2; HttpOnly".to_string()),
        ];
        let resp_body = vec![0x00, 0x7f, 0xff, 0x42];
        assert!(send_response(req_id, 201, resp_headers, resp_body.clone()));

        let mut resp_buf = Vec::new();
        client.read_to_end(&mut resp_buf).await.unwrap();
        server_task.await.unwrap();

        let (hdr_len, body_start) = find_header_end(&resp_buf).unwrap();
        let hdr_text = std::str::from_utf8(&resp_buf[..hdr_len]).unwrap();
        assert!(
            hdr_text.starts_with("HTTP/1.1 201 Created\r\n"),
            "expected canonical reason 'Created', got:\n{}",
            hdr_text
        );
        assert!(hdr_text.contains("Set-Cookie: a=1; Path=/\r\n"));
        assert!(hdr_text.contains("Set-Cookie: b=2; HttpOnly\r\n"));
        assert_eq!(&resp_buf[body_start..], resp_body.as_slice());
    }

    #[tokio::test]
    async fn rejects_conflicting_content_length_and_transfer_encoding_with_400() {
        let req = b"POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: 5\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n";
        let resp = run_raw_request(req).await;
        assert!(
            resp.starts_with("HTTP/1.1 400"),
            "expected 400 Bad Request, got: {:?}",
            resp
        );
    }

    #[test]
    fn load_shed_503_payload_len_matches_wire_format() {
        let body = "Service Overloaded (KodKodJS Load Shedding)\n";
        assert_eq!(body.len(), 44);
    }
}
