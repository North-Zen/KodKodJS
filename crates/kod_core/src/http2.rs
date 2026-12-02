//! Full binary HTTP/2 (`h2`) server and client implementation for KodKodJS.
//!
//! Supports cleartext h2c (`http://`) and TLS with ALPN `h2` (`https://`),
//! with concurrent multiplexed streams over a single TCP/TLS connection.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use bytes::Bytes;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_rustls::{TlsAcceptor, TlsConnector};

use crate::http::get_runtime;
use crate::tls::{build_client_config_alpn, build_server_config_alpn, parse_server_name};

#[derive(serde::Serialize, Clone, Debug)]
pub struct H2ServerRequestItem {
    pub stream_id: u64,
    pub server_id: u64,
    pub method: String,
    pub url: String,
    pub scheme: String,
    pub headers: HashMap<String, String>,
    pub body_base64: String,
}

struct H2ResponsePayload {
    status: u16,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

#[derive(serde::Serialize, Clone, Debug)]
#[serde(tag = "type")]
pub enum H2ClientEvent {
    #[serde(rename = "connect")]
    Connect { session_id: u64 },
    #[serde(rename = "session_error")]
    SessionError { session_id: u64, error: String },
    #[serde(rename = "close")]
    Close { session_id: u64 },
    #[serde(rename = "response")]
    Response {
        session_id: u64,
        stream_id: u64,
        status: u16,
        headers: HashMap<String, String>,
    },
    #[serde(rename = "data")]
    Data {
        session_id: u64,
        stream_id: u64,
        data_base64: String,
    },
    #[serde(rename = "end")]
    End { session_id: u64, stream_id: u64 },
    #[serde(rename = "stream_error")]
    StreamError {
        session_id: u64,
        stream_id: u64,
        error: String,
    },
}

enum H2ClientCmd {
    Request {
        stream_id: u64,
        method: String,
        path: String,
        headers: HashMap<String, String>,
        body: Vec<u8>,
    },
    Close,
}

static NEXT_SERVER_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_STREAM_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_CLIENT_STREAM_ID: AtomicU64 = AtomicU64::new(1);

static ACTIVE_H2_SERVERS: crate::runtime_state::ScopedCounter =
    crate::runtime_state::ScopedCounter::new();
static ACTIVE_H2_SESSIONS: crate::runtime_state::ScopedCounter =
    crate::runtime_state::ScopedCounter::new();

static H2_SERVER_REQUESTS: crate::runtime_state::ScopedEventQueue<H2ServerRequestItem> =
    crate::runtime_state::ScopedEventQueue::new();
static PENDING_H2_RESPONSES: LazyLock<Mutex<HashMap<u64, oneshot::Sender<H2ResponsePayload>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static H2_SERVER_SHUTDOWNS: LazyLock<Mutex<HashMap<u64, broadcast::Sender<()>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static H2_SERVER_OWNERS: LazyLock<Mutex<HashMap<u64, crate::runtime_state::RuntimeId>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static H2_CLIENT_EVENTS: crate::runtime_state::ScopedEventQueue<H2ClientEvent> =
    crate::runtime_state::ScopedEventQueue::new();
static H2_CLIENT_SESSIONS: LazyLock<Mutex<HashMap<u64, mpsc::UnboundedSender<H2ClientCmd>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn push_client_event(runtime_id: crate::runtime_state::RuntimeId, ev: H2ClientEvent) {
    H2_CLIENT_EVENTS.push(runtime_id, ev);
}

pub fn has_active_h2_work() -> bool {
    let runtime_id = crate::runtime_state::current_runtime_id();
    ACTIVE_H2_SERVERS.get(runtime_id) > 0 || ACTIVE_H2_SESSIONS.get(runtime_id) > 0
}

pub(crate) fn cleanup_runtime(runtime_id: crate::runtime_state::RuntimeId) {
    H2_SERVER_REQUESTS.remove_runtime(runtime_id);
    H2_CLIENT_EVENTS.remove_runtime(runtime_id);
    ACTIVE_H2_SERVERS.clear(runtime_id);
    ACTIVE_H2_SESSIONS.clear(runtime_id);
    let owned: Vec<u64> = H2_SERVER_OWNERS
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(&id, &owner)| (owner == runtime_id).then_some(id))
        .collect();
    for server_id in owned {
        let _ = close_server(server_id);
    }
}

fn is_hop_by_hop_header(name_lower: &str) -> bool {
    matches!(
        name_lower,
        "connection" | "transfer-encoding" | "keep-alive" | "upgrade" | "proxy-connection"
    )
}

const DEFAULT_MAX_H2_STREAM_BODY_BYTES: usize = 16 * 1024 * 1024; // 16 MiB
const H2_INITIAL_WINDOW_SIZE: u32 = 256 * 1024; // 256 KiB
const H2_MAX_CONCURRENT_STREAMS: u32 = 256;

async fn handle_h2_server_stream(
    runtime_id: crate::runtime_state::RuntimeId,
    server_id: u64,
    is_secure: bool,
    request: http::Request<h2::RecvStream>,
    respond: h2::server::SendResponse<Bytes>,
) {
    handle_h2_server_stream_with_limit(
        runtime_id,
        server_id,
        is_secure,
        request,
        respond,
        DEFAULT_MAX_H2_STREAM_BODY_BYTES,
    )
    .await;
}

async fn handle_h2_server_stream_with_limit(
    runtime_id: crate::runtime_state::RuntimeId,
    server_id: u64,
    is_secure: bool,
    request: http::Request<h2::RecvStream>,
    mut respond: h2::server::SendResponse<Bytes>,
    max_stream_bytes: usize,
) {
    let (parts, mut body) = request.into_parts();
    let mut body_bytes = Vec::new();
    while let Some(chunk_res) = body.data().await {
        match chunk_res {
            Ok(chunk) => {
                let len = chunk.len();
                let next_len = match body_bytes.len().checked_add(len) {
                    Some(n) => n,
                    None => {
                        if let Ok(resp) = http::Response::builder()
                            .status(http::StatusCode::PAYLOAD_TOO_LARGE)
                            .body(())
                        {
                            let _ = respond.send_response(resp, true);
                        }
                        return;
                    }
                };
                if next_len > max_stream_bytes {
                    if let Ok(resp) = http::Response::builder()
                        .status(http::StatusCode::PAYLOAD_TOO_LARGE)
                        .body(())
                    {
                        let _ = respond.send_response(resp, true);
                    }
                    return;
                }
                body_bytes.extend_from_slice(&chunk);
                let _ = body.flow_control().release_capacity(len);
            }
            Err(_) => return,
        }
    }

    let method = parts.method.as_str().to_string();
    let url = parts
        .uri
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/")
        .to_string();

    let mut headers = HashMap::new();
    for (name, val) in parts.headers.iter() {
        if let Ok(v) = val.to_str() {
            headers.insert(name.as_str().to_ascii_lowercase(), v.to_string());
        }
    }
    if let Some(auth) = parts.uri.authority() {
        headers
            .entry("host".to_string())
            .or_insert_with(|| auth.as_str().to_string());
    }

    let stream_id = NEXT_STREAM_ID.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = oneshot::channel::<H2ResponsePayload>();
    PENDING_H2_RESPONSES.lock().unwrap().insert(stream_id, tx);

    H2_SERVER_REQUESTS.push(
        runtime_id,
        H2ServerRequestItem {
            stream_id,
            server_id,
            method,
            url,
            scheme: if is_secure {
                "https".to_string()
            } else {
                "http".to_string()
            },
            headers,
            body_base64: B64.encode(&body_bytes),
        },
    );

    if let Ok(payload) = rx.await {
        let Ok(status) = http::StatusCode::from_u16(payload.status) else {
            respond.send_reset(h2::Reason::INTERNAL_ERROR);
            return;
        };
        let mut builder = http::Response::builder().status(status);
        for (k, v) in payload.headers {
            let lower = k.to_ascii_lowercase();
            if lower.starts_with(':') || is_hop_by_hop_header(&lower) {
                continue;
            }
            if let (Ok(hn), Ok(hv)) = (
                http::header::HeaderName::from_bytes(lower.as_bytes()),
                http::header::HeaderValue::from_str(&v),
            ) {
                builder = builder.header(hn, hv);
            }
        }
        if let Ok(resp) = builder.body(()) {
            let empty_body = payload.body.is_empty();
            if let Ok(mut send_stream) = respond.send_response(resp, empty_body) {
                if !empty_body {
                    let _ = send_stream.send_data(Bytes::from(payload.body), true);
                }
            }
        }
    }
}

async fn handle_h2_server_conn<IO>(
    runtime_id: crate::runtime_state::RuntimeId,
    io: IO,
    server_id: u64,
    is_secure: bool,
) where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut builder = h2::server::Builder::new();
    builder
        .initial_window_size(H2_INITIAL_WINDOW_SIZE)
        .max_concurrent_streams(H2_MAX_CONCURRENT_STREAMS);
    let mut conn = match builder.handshake(io).await {
        Ok(c) => c,
        Err(e) => {
            tracing::debug!("h2 server handshake failed: {}", e);
            return;
        }
    };

    while let Some(result) = conn.accept().await {
        match result {
            Ok((request, respond)) => {
                tokio::spawn(handle_h2_server_stream(
                    runtime_id, server_id, is_secure, request, respond,
                ));
            }
            Err(e) => {
                tracing::debug!("h2 server stream accept error: {}", e);
                break;
            }
        }
    }
}

pub fn start_server(
    port: u16,
    host: &str,
    cert_pem: &str,
    key_pem: &str,
) -> Result<(u64, u16), String> {
    let is_secure = !cert_pem.trim().is_empty() && !key_pem.trim().is_empty();
    let tls_acceptor = if is_secure {
        let cfg = build_server_config_alpn(
            cert_pem,
            key_pem,
            vec![b"h2".to_vec(), b"http/1.1".to_vec()],
        )?;
        Some(TlsAcceptor::from(cfg))
    } else {
        None
    };

    let runtime_id = crate::runtime_state::current_runtime_id();
    let server_id = NEXT_SERVER_ID.fetch_add(1, Ordering::SeqCst);
    let bound = crate::net_common::prepare_tcp_server(port, host, server_id, &H2_SERVER_SHUTDOWNS)?;
    let actual_port = bound.bound_addr.port();
    H2_SERVER_OWNERS
        .lock()
        .unwrap()
        .insert(server_id, runtime_id);
    ACTIVE_H2_SERVERS.inc(runtime_id);

    crate::net_common::spawn_tcp_accept_loop(
        get_runtime(),
        "h2",
        bound,
        true,
        move |stream, _peer| {
            let _ = stream.set_nodelay(true);
            if let Some(ref acceptor) = tls_acceptor {
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    match acceptor.accept(stream).await {
                        Ok(tls_stream) => {
                            handle_h2_server_conn(runtime_id, tls_stream, server_id, true).await;
                        }
                        Err(e) => {
                            tracing::debug!("h2 TLS accept error: {}", e);
                        }
                    }
                });
            } else {
                tokio::spawn(handle_h2_server_conn(runtime_id, stream, server_id, false));
            }
        },
        || {},
    );

    Ok((server_id, actual_port))
}

pub fn poll_server_requests() -> String {
    H2_SERVER_REQUESTS.drain_json(crate::runtime_state::current_runtime_id())
}

pub fn send_response(
    stream_id: u64,
    status: u16,
    headers: HashMap<String, String>,
    body_base64: &str,
) -> bool {
    if http::StatusCode::from_u16(status).is_err() {
        PENDING_H2_RESPONSES.lock().unwrap().remove(&stream_id);
        return false;
    }
    let body = B64.decode(body_base64.as_bytes()).unwrap_or_default();
    if let Some(tx) = PENDING_H2_RESPONSES.lock().unwrap().remove(&stream_id) {
        tx.send(H2ResponsePayload {
            status,
            headers,
            body,
        })
        .is_ok()
    } else {
        false
    }
}

pub fn close_server(server_id: u64) -> bool {
    let owner = H2_SERVER_OWNERS.lock().unwrap().remove(&server_id);
    if crate::net_common::shutdown_server(&H2_SERVER_SHUTDOWNS, server_id) {
        if let Some(runtime_id) = owner {
            ACTIVE_H2_SERVERS.dec(runtime_id);
        }
        true
    } else {
        false
    }
}

fn parse_h2_url(raw_url: &str) -> Result<(bool, String, u16, String), String> {
    let trimmed = raw_url.trim();
    let (is_tls, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("Unsupported HTTP/2 URL scheme: {}", raw_url));
    };

    let authority = rest.split('/').next().unwrap_or(rest);
    if authority.is_empty() {
        return Err(format!("Missing host in HTTP/2 URL: {}", raw_url));
    }

    let default_port = if is_tls { 443 } else { 80 };
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        if let Some(end_bracket) = stripped.find(']') {
            let h = &stripped[..end_bracket];
            let after = &stripped[end_bracket + 1..];
            let p = if let Some(port_str) = after.strip_prefix(':') {
                port_str.parse::<u16>().unwrap_or(default_port)
            } else {
                default_port
            };
            (h.to_string(), p)
        } else {
            return Err(format!("Invalid IPv6 authority in URL: {}", raw_url));
        }
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        let p = p_str.parse::<u16>().unwrap_or(default_port);
        (h.to_string(), p)
    } else {
        (authority.to_string(), default_port)
    };

    let connect_host = if host == "localhost" {
        "127.0.0.1".to_string()
    } else {
        host.clone()
    };

    Ok((is_tls, connect_host, port, authority.to_string()))
}

async fn run_client_session<IO>(
    runtime_id: crate::runtime_state::RuntimeId,
    session_id: u64,
    is_tls: bool,
    authority: String,
    io: IO,
    mut cmd_rx: mpsc::UnboundedReceiver<H2ClientCmd>,
) where
    IO: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let mut client_builder = h2::client::Builder::new();
    client_builder
        .initial_window_size(H2_INITIAL_WINDOW_SIZE)
        .max_concurrent_streams(H2_MAX_CONCURRENT_STREAMS);
    let (send_request, conn) = match client_builder.handshake(io).await {
        Ok(pair) => pair,
        Err(e) => {
            push_client_event(
                runtime_id,
                H2ClientEvent::SessionError {
                    session_id,
                    error: format!("HTTP/2 client handshake failed: {}", e),
                },
            );
            return;
        }
    };

    tokio::spawn(async move {
        if let Err(e) = conn.await {
            tracing::debug!("h2 client connection driver ended: {}", e);
        }
    });

    push_client_event(runtime_id, H2ClientEvent::Connect { session_id });

    let scheme = if is_tls { "https" } else { "http" };
    while let Some(cmd) = cmd_rx.recv().await {
        match cmd {
            H2ClientCmd::Request {
                stream_id,
                method,
                path,
                headers,
                body,
            } => {
                let client = send_request.clone();
                let auth = authority.clone();
                tokio::spawn(async move {
                    let mut ready_client = match client.ready().await {
                        Ok(c) => c,
                        Err(e) => {
                            push_client_event(
                                runtime_id,
                                H2ClientEvent::StreamError {
                                    session_id,
                                    stream_id,
                                    error: format!("h2 client ready failed: {}", e),
                                },
                            );
                            return;
                        }
                    };

                    let norm_path = if path.starts_with('/') {
                        path
                    } else {
                        format!("/{}", path)
                    };
                    let uri_str = format!("{}://{}{}", scheme, auth, norm_path);
                    let parsed_method =
                        http::Method::from_bytes(method.as_bytes()).unwrap_or(http::Method::GET);

                    let mut builder = http::Request::builder()
                        .method(parsed_method)
                        .uri(uri_str.as_str());

                    for (k, v) in headers {
                        let lower = k.to_ascii_lowercase();
                        if lower.starts_with(':') || lower == "host" || is_hop_by_hop_header(&lower)
                        {
                            continue;
                        }
                        if let (Ok(hn), Ok(hv)) = (
                            http::header::HeaderName::from_bytes(lower.as_bytes()),
                            http::header::HeaderValue::from_str(&v),
                        ) {
                            builder = builder.header(hn, hv);
                        }
                    }

                    let req = match builder.body(()) {
                        Ok(r) => r,
                        Err(e) => {
                            push_client_event(
                                runtime_id,
                                H2ClientEvent::StreamError {
                                    session_id,
                                    stream_id,
                                    error: format!("Invalid h2 request: {}", e),
                                },
                            );
                            return;
                        }
                    };

                    let empty_body = body.is_empty();
                    let (resp_fut, mut send_stream) =
                        match ready_client.send_request(req, empty_body) {
                            Ok(pair) => pair,
                            Err(e) => {
                                push_client_event(
                                    runtime_id,
                                    H2ClientEvent::StreamError {
                                        session_id,
                                        stream_id,
                                        error: format!("h2 send_request failed: {}", e),
                                    },
                                );
                                return;
                            }
                        };

                    if !empty_body {
                        if let Err(e) = send_stream.send_data(Bytes::from(body), true) {
                            push_client_event(
                                runtime_id,
                                H2ClientEvent::StreamError {
                                    session_id,
                                    stream_id,
                                    error: format!("h2 send_data failed: {}", e),
                                },
                            );
                            return;
                        }
                    }

                    let resp = match resp_fut.await {
                        Ok(r) => r,
                        Err(e) => {
                            push_client_event(
                                runtime_id,
                                H2ClientEvent::StreamError {
                                    session_id,
                                    stream_id,
                                    error: format!("h2 response error: {}", e),
                                },
                            );
                            return;
                        }
                    };

                    let status = resp.status().as_u16();
                    let mut resp_headers = HashMap::new();
                    for (k, v) in resp.headers().iter() {
                        if let Ok(val) = v.to_str() {
                            resp_headers.insert(k.as_str().to_ascii_lowercase(), val.to_string());
                        }
                    }
                    push_client_event(
                        runtime_id,
                        H2ClientEvent::Response {
                            session_id,
                            stream_id,
                            status,
                            headers: resp_headers,
                        },
                    );

                    let mut recv_body = resp.into_body();
                    let mut total_recv: usize = 0;
                    while let Some(chunk_res) = recv_body.data().await {
                        match chunk_res {
                            Ok(chunk) => {
                                let len = chunk.len();
                                total_recv = match total_recv.checked_add(len) {
                                    Some(n) if n <= DEFAULT_MAX_H2_STREAM_BODY_BYTES => n,
                                    _ => {
                                        push_client_event(
                                            runtime_id,
                                            H2ClientEvent::StreamError {
                                                session_id,
                                                stream_id,
                                                error: format!(
                                                    "h2 response stream exceeds maximum size ({} bytes)",
                                                    DEFAULT_MAX_H2_STREAM_BODY_BYTES
                                                ),
                                            },
                                        );
                                        return;
                                    }
                                };
                                push_client_event(
                                    runtime_id,
                                    H2ClientEvent::Data {
                                        session_id,
                                        stream_id,
                                        data_base64: B64.encode(&chunk),
                                    },
                                );
                                let _ = recv_body.flow_control().release_capacity(len);
                            }
                            Err(e) => {
                                push_client_event(
                                    runtime_id,
                                    H2ClientEvent::StreamError {
                                        session_id,
                                        stream_id,
                                        error: format!("h2 body recv error: {}", e),
                                    },
                                );
                                return;
                            }
                        }
                    }

                    push_client_event(
                        runtime_id,
                        H2ClientEvent::End {
                            session_id,
                            stream_id,
                        },
                    );
                });
            }
            H2ClientCmd::Close => {
                break;
            }
        }
    }
}

pub fn connect_client(url: &str, reject_unauthorized: bool) -> Result<u64, String> {
    let runtime_id = crate::runtime_state::current_runtime_id();
    let (is_tls, connect_host, port, authority) = parse_h2_url(url)?;
    let session_id = NEXT_SESSION_ID.fetch_add(1, Ordering::SeqCst);
    ACTIVE_H2_SESSIONS.inc(runtime_id);

    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<H2ClientCmd>();
    H2_CLIENT_SESSIONS
        .lock()
        .unwrap()
        .insert(session_id, cmd_tx);

    get_runtime().spawn(async move {
        let tcp_res = TcpStream::connect((connect_host.as_str(), port)).await;
        match tcp_res {
            Ok(tcp_stream) => {
                let _ = tcp_stream.set_nodelay(true);
                if is_tls {
                    let cfg = build_client_config_alpn(reject_unauthorized, vec![b"h2".to_vec()]);
                    let connector = TlsConnector::from(cfg);
                    let tls_host = authority
                        .split(':')
                        .next()
                        .unwrap_or(connect_host.as_str())
                        .trim_matches(|c| c == '[' || c == ']');
                    match parse_server_name(tls_host) {
                        Ok(server_name) => match connector.connect(server_name, tcp_stream).await {
                            Ok(tls_stream) => {
                                run_client_session(
                                    runtime_id, session_id, true, authority, tls_stream, cmd_rx,
                                )
                                .await;
                            }
                            Err(e) => {
                                push_client_event(
                                    runtime_id,
                                    H2ClientEvent::SessionError {
                                        session_id,
                                        error: format!("TLS connect failed: {}", e),
                                    },
                                );
                            }
                        },
                        Err(e) => {
                            push_client_event(
                                runtime_id,
                                H2ClientEvent::SessionError {
                                    session_id,
                                    error: e,
                                },
                            );
                        }
                    }
                } else {
                    run_client_session(
                        runtime_id, session_id, false, authority, tcp_stream, cmd_rx,
                    )
                    .await;
                }
            }
            Err(e) => {
                push_client_event(
                    runtime_id,
                    H2ClientEvent::SessionError {
                        session_id,
                        error: format!("TCP connect failed: {}", e),
                    },
                );
            }
        }

        H2_CLIENT_SESSIONS.lock().unwrap().remove(&session_id);
        ACTIVE_H2_SESSIONS.dec(runtime_id);
        push_client_event(runtime_id, H2ClientEvent::Close { session_id });
    });

    Ok(session_id)
}

pub fn client_request(
    session_id: u64,
    method: &str,
    path: &str,
    headers: HashMap<String, String>,
    body_base64: &str,
) -> Result<u64, String> {
    let body = B64.decode(body_base64.as_bytes()).unwrap_or_default();
    let stream_id = NEXT_CLIENT_STREAM_ID.fetch_add(1, Ordering::SeqCst);
    let sessions = H2_CLIENT_SESSIONS.lock().unwrap();
    let tx = sessions
        .get(&session_id)
        .ok_or_else(|| format!("Unknown HTTP/2 session {}", session_id))?;
    tx.send(H2ClientCmd::Request {
        stream_id,
        method: method.to_string(),
        path: path.to_string(),
        headers,
        body,
    })
    .map_err(|_| format!("HTTP/2 session {} is closed", session_id))?;
    Ok(stream_id)
}

pub fn close_client(session_id: u64) -> bool {
    let tx_opt = H2_CLIENT_SESSIONS.lock().unwrap().remove(&session_id);
    if let Some(tx) = tx_opt {
        let _ = tx.send(H2ClientCmd::Close);
        true
    } else {
        false
    }
}

pub fn poll_client_events() -> String {
    H2_CLIENT_EVENTS.drain_json(crate::runtime_state::current_runtime_id())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn h2_server_stream_rejects_oversized_body_with_413() {
        let rt_id = crate::runtime_state::current_runtime_id();
        let (client_io, server_io) = tokio::io::duplex(65536);

        let srv_task = tokio::spawn(async move {
            let mut builder = h2::server::Builder::new();
            builder.initial_window_size(H2_INITIAL_WINDOW_SIZE);
            let mut conn = builder.handshake(server_io).await.unwrap();
            while let Some(res) = conn.accept().await {
                if let Ok((req, resp)) = res {
                    tokio::spawn(handle_h2_server_stream_with_limit(
                        rt_id, 999_888, false, req, resp, 64,
                    ));
                }
            }
        });

        let (mut send_req, conn) = h2::client::handshake(client_io).await.unwrap();
        let conn_task = tokio::spawn(async move {
            let _ = conn.await;
        });

        let req = http::Request::builder()
            .method("POST")
            .uri("http://localhost/upload")
            .body(())
            .unwrap();
        let (resp_fut, mut send_stream) = send_req.send_request(req, false).unwrap();
        send_stream
            .send_data(Bytes::from(vec![b'a'; 128]), true)
            .unwrap();

        let resp = resp_fut.await.unwrap();
        assert_eq!(resp.status(), http::StatusCode::PAYLOAD_TOO_LARGE);
        drop(send_stream);
        drop(send_req);
        conn_task.abort();
        srv_task.abort();

        // Ensure rejected request was NOT queued for JS
        let queued =
            H2_SERVER_REQUESTS.with_vec(rt_id, |reqs| reqs.iter().any(|r| r.server_id == 999_888));
        assert!(!queued);
    }

    #[test]
    fn send_response_rejects_invalid_status_code() {
        assert!(!send_response(999_999, 99, HashMap::new(), ""));
        assert!(!send_response(999_999, 1000, HashMap::new(), ""));
    }
}
