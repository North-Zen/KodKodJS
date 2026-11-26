//! HTTP Server implementation for KodKodJS
//!
//! Provides Tokio-based async TCP listening, HTTP/1.1 request parsing,
//! and response dispatching for `node:http`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

#[derive(serde::Serialize, Clone, Debug)]
pub struct HttpRequestItem {
    pub id: u64,
    pub server_id: u64,
    pub method: String,
    pub url: String,
    pub headers: HashMap<String, String>,
    pub body: String,
}

pub struct HttpResponseItem {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: String,
}

static NEXT_SERVER_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_SERVERS: AtomicU64 = AtomicU64::new(0);

static INCOMING_REQUESTS: LazyLock<Mutex<Vec<HttpRequestItem>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));
static PENDING_RESPONSES: LazyLock<Mutex<HashMap<u64, oneshot::Sender<HttpResponseItem>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static SERVER_SHUTDOWNS: LazyLock<Mutex<HashMap<u64, tokio::sync::broadcast::Sender<()>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static TOKIO_RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

pub fn get_runtime() -> &'static tokio::runtime::Runtime {
    TOKIO_RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("Failed to initialize Tokio runtime for HTTP")
    })
}

pub fn start_listener(port: u16, host: &str) -> Result<u64, String> {
    let bind_host = if host.is_empty() || host == "localhost" {
        "127.0.0.1"
    } else {
        host
    };
    let addr = format!("{}:{}", bind_host, port);
    let std_listener = std::net::TcpListener::bind(&addr).map_err(|e| e.to_string())?;
    std_listener
        .set_nonblocking(true)
        .map_err(|e| e.to_string())?;

    let server_id = NEXT_SERVER_ID.fetch_add(1, Ordering::SeqCst);
    ACTIVE_SERVERS.fetch_add(1, Ordering::SeqCst);

    let (shutdown_tx, mut shutdown_rx) = tokio::sync::broadcast::channel(1);
    SERVER_SHUTDOWNS
        .lock()
        .unwrap()
        .insert(server_id, shutdown_tx);

    get_runtime().spawn(async move {
        let listener = match TcpListener::from_std(std_listener) {
            Ok(l) => l,
            Err(e) => {
                tracing::error!("Failed to convert std listener to tokio: {}", e);
                return;
            }
        };

        loop {
            tokio::select! {
                _ = shutdown_rx.recv() => {
                    break;
                }
                res = listener.accept() => {
                    match res {
                        Ok((mut socket, _addr)) => {
                            tokio::spawn(async move {
                                handle_connection(server_id, &mut socket).await;
                            });
                        }
                        Err(e) => {
                            tracing::error!("HTTP listener accept error: {}", e);
                            break;
                        }
                    }
                }
            }
        }
    });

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

async fn handle_connection(server_id: u64, socket: &mut tokio::net::TcpStream) {
    let mut buf = vec![0u8; 8192];
    let mut total_read = 0;
    let mut header_end = None;

    while total_read < buf.len() {
        match socket.read(&mut buf[total_read..]).await {
            Ok(0) => return,
            Ok(n) => {
                total_read += n;
                if let Some(pos) = find_header_end(&buf[..total_read]) {
                    header_end = Some(pos);
                    break;
                }
            }
            Err(_) => return,
        }
    }

    let (header_bytes_len, body_start_offset) = match header_end {
        Some(pair) => pair,
        None => return,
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

    let mut headers = HashMap::new();
    let mut content_length: usize = 0;

    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                if let Ok(len) = val.parse::<usize>() {
                    content_length = len;
                }
            }
            headers.insert(key, val);
        }
    }

    let already_read_body = total_read.saturating_sub(body_start_offset);
    let mut body_bytes = buf[body_start_offset..total_read].to_vec();

    if content_length > already_read_body {
        let remaining = content_length - already_read_body;
        let mut extra = vec![0u8; remaining];
        if socket.read_exact(&mut extra).await.is_ok() {
            body_bytes.extend(extra);
        }
    }

    let body = String::from_utf8_lossy(&body_bytes).to_string();
    let req_id = NEXT_REQ_ID.fetch_add(1, Ordering::SeqCst);

    let (tx, rx) = oneshot::channel();
    PENDING_RESPONSES.lock().unwrap().insert(req_id, tx);

    INCOMING_REQUESTS.lock().unwrap().push(HttpRequestItem {
        id: req_id,
        server_id,
        method,
        url,
        headers,
        body,
    });

    if let Ok(resp) = rx.await {
        let reason = match resp.status {
            200 => "OK",
            201 => "Created",
            202 => "Accepted",
            204 => "No Content",
            301 => "Moved Permanently",
            302 => "Found",
            304 => "Not Modified",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            500 => "Internal Server Error",
            _ => "OK",
        };

        let body_bytes = resp.body.into_bytes();
        let mut wire = format!("HTTP/1.1 {} {}\r\n", resp.status, reason);
        let mut has_content_length = false;
        let mut has_connection = false;

        for (k, v) in &resp.headers {
            if k.eq_ignore_ascii_case("content-length") {
                has_content_length = true;
            }
            if k.eq_ignore_ascii_case("connection") {
                has_connection = true;
            }
            wire.push_str(&format!("{}: {}\r\n", k, v));
        }

        if !has_content_length {
            wire.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
        }
        if !has_connection {
            wire.push_str("Connection: close\r\n");
        }
        wire.push_str("\r\n");

        let mut out = wire.into_bytes();
        out.extend(body_bytes);
        let _ = socket.write_all(&out).await;
        let _ = socket.flush().await;
    }
}

pub fn poll_requests() -> String {
    let mut reqs = INCOMING_REQUESTS.lock().unwrap();
    if reqs.is_empty() {
        "[]".to_string()
    } else {
        let drained: Vec<HttpRequestItem> = reqs.drain(..).collect();
        serde_json::to_string(&drained).unwrap_or_else(|_| "[]".to_string())
    }
}

pub fn send_response(
    req_id: u64,
    status: u16,
    headers: HashMap<String, String>,
    body: String,
) -> bool {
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

pub fn stop_server(server_id: u64) {
    if let Some(tx) = SERVER_SHUTDOWNS.lock().unwrap().remove(&server_id) {
        let _ = tx.send(());
        ACTIVE_SERVERS.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn has_active_servers() -> bool {
    ACTIVE_SERVERS.load(Ordering::SeqCst) > 0
}
