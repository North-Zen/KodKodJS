//! WebSocket client (`ws://` / `wss://`) and server implementation using `tokio-tungstenite`.

use futures_util::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::Message;

#[derive(serde::Serialize, Clone, Debug)]
#[serde(tag = "type")]
pub enum WsEvent {
    #[serde(rename = "open")]
    Open { id: u64, protocol: String },
    #[serde(rename = "message")]
    Message {
        id: u64,
        is_binary: bool,
        data: String,
    },
    #[serde(rename = "close")]
    Close {
        id: u64,
        code: u16,
        reason: String,
        was_clean: bool,
    },
    #[serde(rename = "error")]
    Error { id: u64, error: String },
    #[serde(rename = "server_connection")]
    ServerConnection {
        server_id: u64,
        socket_id: u64,
        remote_addr: String,
    },
}

enum WsOutgoing {
    Text(String),
    Binary(Vec<u8>),
    Close(Option<(u16, String)>),
}

static NEXT_WS_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_WS_SERVER_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_WS_SOCKETS: AtomicU64 = AtomicU64::new(0);
static ACTIVE_WS_SERVERS: AtomicU64 = AtomicU64::new(0);

static WS_EVENTS_QUEUE: LazyLock<Mutex<Vec<WsEvent>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static WS_WRITERS: LazyLock<Mutex<HashMap<u64, mpsc::Sender<WsOutgoing>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WS_SERVER_SHUTDOWNS: LazyLock<Mutex<HashMap<u64, tokio::sync::broadcast::Sender<()>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn push_event(ev: WsEvent) {
    WS_EVENTS_QUEUE.lock().unwrap().push(ev);
}

pub fn poll_ws_events() -> String {
    let mut q = WS_EVENTS_QUEUE.lock().unwrap();
    if q.is_empty() {
        "[]".to_string()
    } else {
        let drained: Vec<WsEvent> = q.drain(..).collect();
        serde_json::to_string(&drained).unwrap_or_else(|_| "[]".to_string())
    }
}

pub fn has_active_ws_work() -> bool {
    ACTIVE_WS_SOCKETS.load(Ordering::SeqCst) > 0 || ACTIVE_WS_SERVERS.load(Ordering::SeqCst) > 0
}

async fn run_ws_stream<S>(
    id: u64,
    ws_stream: S,
    tx: mpsc::Sender<WsOutgoing>,
    mut rx: mpsc::Receiver<WsOutgoing>,
) where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>>
        + futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error>
        + Unpin
        + Send
        + 'static,
{
    let (mut write, mut read) = ws_stream.split();

    let write_task = tokio::spawn(async move {
        while let Some(cmd) = rx.recv().await {
            let msg = match cmd {
                WsOutgoing::Text(t) => Message::Text(t.into()),
                WsOutgoing::Binary(b) => Message::Binary(b.into()),
                WsOutgoing::Close(opt) => {
                    let frame = opt.map(|(code, reason)| CloseFrame {
                        code: CloseCode::from(code),
                        reason: reason.into(),
                    });
                    let _ = write.send(Message::Close(frame)).await;
                    let _ = write.close().await;
                    break;
                }
            };
            if write.send(msg).await.is_err() {
                break;
            }
        }
    });

    let mut close_code: u16 = 1005;
    let mut close_reason = String::new();
    let mut was_clean = false;

    while let Some(item) = read.next().await {
        match item {
            Ok(Message::Text(text)) => {
                push_event(WsEvent::Message {
                    id,
                    is_binary: false,
                    data: text.to_string(),
                });
            }
            Ok(Message::Binary(bin)) => {
                push_event(WsEvent::Message {
                    id,
                    is_binary: true,
                    data: hex::encode(&bin),
                });
            }
            Ok(Message::Close(frame)) => {
                was_clean = true;
                if let Some(f) = frame {
                    close_code = f.code.into();
                    close_reason = f.reason.to_string();
                } else {
                    close_code = 1000;
                }
                let _ = tx.try_send(WsOutgoing::Close(Some((close_code, close_reason.clone()))));
                break;
            }
            Ok(Message::Ping(_)) | Ok(Message::Pong(_)) | Ok(Message::Frame(_)) => {}
            Err(e) => {
                push_event(WsEvent::Error {
                    id,
                    error: e.to_string(),
                });
                close_code = 1006;
                break;
            }
        }
    }

    drop(tx);
    let _ = tokio::time::timeout(std::time::Duration::from_millis(500), write_task).await;
    WS_WRITERS.lock().unwrap().remove(&id);
    ACTIVE_WS_SOCKETS.fetch_sub(1, Ordering::SeqCst);
    push_event(WsEvent::Close {
        id,
        code: close_code,
        reason: close_reason,
        was_clean,
    });
}

pub fn ws_connect(url: &str) -> u64 {
    let id = NEXT_WS_ID.fetch_add(1, Ordering::SeqCst);
    ACTIVE_WS_SOCKETS.fetch_add(1, Ordering::SeqCst);

    let (tx, rx) = mpsc::channel::<WsOutgoing>(256);
    WS_WRITERS.lock().unwrap().insert(id, tx.clone());

    let url_owned = url.to_string();
    let rt = crate::http::get_runtime();
    rt.spawn(async move {
        match tokio_tungstenite::connect_async(&url_owned).await {
            Ok((ws_stream, response)) => {
                let protocol = response
                    .headers()
                    .get("sec-websocket-protocol")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                push_event(WsEvent::Open { id, protocol });
                run_ws_stream(id, ws_stream, tx, rx).await;
            }
            Err(e) => {
                WS_WRITERS.lock().unwrap().remove(&id);
                ACTIVE_WS_SOCKETS.fetch_sub(1, Ordering::SeqCst);
                push_event(WsEvent::Error {
                    id,
                    error: e.to_string(),
                });
                push_event(WsEvent::Close {
                    id,
                    code: 1006,
                    reason: e.to_string(),
                    was_clean: false,
                });
            }
        }
    });

    id
}

pub fn ws_send(id: u64, is_binary: bool, data: &str) -> Result<(), String> {
    let tx = {
        let writers = WS_WRITERS.lock().unwrap();
        writers.get(&id).cloned()
    };
    let Some(tx) = tx else {
        return Err("WebSocket is not open".to_string());
    };
    let msg = if is_binary {
        let bytes = hex::decode(data).map_err(|e| format!("Invalid binary hex: {}", e))?;
        WsOutgoing::Binary(bytes)
    } else {
        WsOutgoing::Text(data.to_string())
    };
    tx.try_send(msg)
        .map_err(|e| format!("Failed to queue WebSocket message: {}", e))
}

pub fn ws_close(id: u64, code: Option<u16>, reason: &str) {
    let tx = {
        let writers = WS_WRITERS.lock().unwrap();
        writers.get(&id).cloned()
    };
    if let Some(tx) = tx {
        let close_opt = code.map(|c| (c, reason.to_string()));
        let _ = tx.try_send(WsOutgoing::Close(close_opt));
    }
}

pub fn ws_server_start(port: u16, host: &str) -> Result<(u64, u16), String> {
    let server_id = NEXT_WS_SERVER_ID.fetch_add(1, Ordering::SeqCst);
    let bound = crate::net_common::prepare_tcp_server(port, host, server_id, &WS_SERVER_SHUTDOWNS)?;
    let bound_port = bound.bound_addr.port();
    ACTIVE_WS_SERVERS.fetch_add(1, Ordering::SeqCst);

    crate::net_common::spawn_tcp_accept_loop(
        crate::http::get_runtime(),
        "WS",
        bound,
        false,
        move |stream, peer_addr| {
            let socket_id = NEXT_WS_ID.fetch_add(1, Ordering::SeqCst);
            ACTIVE_WS_SOCKETS.fetch_add(1, Ordering::SeqCst);
            let (tx, rx) = mpsc::channel::<WsOutgoing>(256);
            WS_WRITERS.lock().unwrap().insert(socket_id, tx.clone());

            tokio::spawn(async move {
                match tokio_tungstenite::accept_async(stream).await {
                    Ok(ws_stream) => {
                        push_event(WsEvent::ServerConnection {
                            server_id,
                            socket_id,
                            remote_addr: peer_addr.to_string(),
                        });
                        run_ws_stream(socket_id, ws_stream, tx, rx).await;
                    }
                    Err(e) => {
                        WS_WRITERS.lock().unwrap().remove(&socket_id);
                        ACTIVE_WS_SOCKETS.fetch_sub(1, Ordering::SeqCst);
                        tracing::warn!("WebSocket handshake failed: {}", e);
                    }
                }
            });
        },
        || {
            ACTIVE_WS_SERVERS.fetch_sub(1, Ordering::SeqCst);
        },
    );

    Ok((server_id, bound_port))
}

pub fn ws_server_close(server_id: u64) {
    let _ = crate::net_common::shutdown_server(&WS_SERVER_SHUTDOWNS, server_id);
}
