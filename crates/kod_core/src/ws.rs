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

use crate::runtime_state::{current_runtime_id, RuntimeId, ScopedCounter, ScopedEventQueue};

enum WsOutgoing {
    Text(String),
    Binary(Vec<u8>),
    Close(Option<(u16, String)>),
}

static NEXT_WS_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_WS_SERVER_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_WS_SOCKETS: ScopedCounter = ScopedCounter::new();
static ACTIVE_WS_SERVERS: ScopedCounter = ScopedCounter::new();

static WS_EVENTS_QUEUE: ScopedEventQueue<WsEvent> = ScopedEventQueue::new();
static WS_WRITERS: LazyLock<Mutex<HashMap<u64, mpsc::Sender<WsOutgoing>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WS_SERVER_SHUTDOWNS: LazyLock<Mutex<HashMap<u64, tokio::sync::broadcast::Sender<()>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WS_SERVER_OWNERS: LazyLock<Mutex<HashMap<u64, RuntimeId>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn push_event(runtime_id: RuntimeId, ev: WsEvent) {
    WS_EVENTS_QUEUE.push(runtime_id, ev);
}

pub fn poll_ws_events() -> String {
    WS_EVENTS_QUEUE.drain_json(current_runtime_id())
}

pub fn has_active_ws_work() -> bool {
    let runtime_id = current_runtime_id();
    ACTIVE_WS_SOCKETS.get(runtime_id) > 0 || ACTIVE_WS_SERVERS.get(runtime_id) > 0
}

pub(crate) fn cleanup_runtime(runtime_id: RuntimeId) {
    WS_EVENTS_QUEUE.remove_runtime(runtime_id);
    ACTIVE_WS_SOCKETS.clear(runtime_id);
    ACTIVE_WS_SERVERS.clear(runtime_id);
    let owned: Vec<u64> = WS_SERVER_OWNERS
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(&id, &owner)| (owner == runtime_id).then_some(id))
        .collect();
    for server_id in owned {
        WS_SERVER_OWNERS.lock().unwrap().remove(&server_id);
        let _ = crate::net_common::shutdown_server(&WS_SERVER_SHUTDOWNS, server_id);
    }
}

async fn run_ws_stream<S>(
    runtime_id: RuntimeId,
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
                push_event(
                    runtime_id,
                    WsEvent::Message {
                        id,
                        is_binary: false,
                        data: text.to_string(),
                    },
                );
            }
            Ok(Message::Binary(bin)) => {
                push_event(
                    runtime_id,
                    WsEvent::Message {
                        id,
                        is_binary: true,
                        data: hex::encode(&bin),
                    },
                );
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
                push_event(
                    runtime_id,
                    WsEvent::Error {
                        id,
                        error: e.to_string(),
                    },
                );
                close_code = 1006;
                break;
            }
        }
    }

    drop(tx);
    let _ = tokio::time::timeout(std::time::Duration::from_millis(500), write_task).await;
    WS_WRITERS.lock().unwrap().remove(&id);
    ACTIVE_WS_SOCKETS.dec(runtime_id);
    push_event(
        runtime_id,
        WsEvent::Close {
            id,
            code: close_code,
            reason: close_reason,
            was_clean,
        },
    );
}

pub fn ws_connect(url: &str) -> u64 {
    let runtime_id = current_runtime_id();
    let id = NEXT_WS_ID.fetch_add(1, Ordering::SeqCst);
    ACTIVE_WS_SOCKETS.inc(runtime_id);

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
                push_event(runtime_id, WsEvent::Open { id, protocol });
                run_ws_stream(runtime_id, id, ws_stream, tx, rx).await;
            }
            Err(e) => {
                WS_WRITERS.lock().unwrap().remove(&id);
                ACTIVE_WS_SOCKETS.dec(runtime_id);
                push_event(
                    runtime_id,
                    WsEvent::Error {
                        id,
                        error: e.to_string(),
                    },
                );
                push_event(
                    runtime_id,
                    WsEvent::Close {
                        id,
                        code: 1006,
                        reason: e.to_string(),
                        was_clean: false,
                    },
                );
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
    let runtime_id = current_runtime_id();
    let server_id = NEXT_WS_SERVER_ID.fetch_add(1, Ordering::SeqCst);
    let bound = crate::net_common::prepare_tcp_server(port, host, server_id, &WS_SERVER_SHUTDOWNS)?;
    let bound_port = bound.bound_addr.port();
    WS_SERVER_OWNERS
        .lock()
        .unwrap()
        .insert(server_id, runtime_id);
    ACTIVE_WS_SERVERS.inc(runtime_id);

    crate::net_common::spawn_tcp_accept_loop(
        crate::http::get_runtime(),
        "WS",
        bound,
        false,
        move |stream, peer_addr| {
            let socket_id = NEXT_WS_ID.fetch_add(1, Ordering::SeqCst);
            ACTIVE_WS_SOCKETS.inc(runtime_id);
            let (tx, rx) = mpsc::channel::<WsOutgoing>(256);
            WS_WRITERS.lock().unwrap().insert(socket_id, tx.clone());

            tokio::spawn(async move {
                match tokio_tungstenite::accept_async(stream).await {
                    Ok(ws_stream) => {
                        push_event(
                            runtime_id,
                            WsEvent::ServerConnection {
                                server_id,
                                socket_id,
                                remote_addr: peer_addr.to_string(),
                            },
                        );
                        run_ws_stream(runtime_id, socket_id, ws_stream, tx, rx).await;
                    }
                    Err(e) => {
                        WS_WRITERS.lock().unwrap().remove(&socket_id);
                        ACTIVE_WS_SOCKETS.dec(runtime_id);
                        tracing::warn!("WebSocket handshake failed: {}", e);
                    }
                }
            });
        },
        move || {
            WS_SERVER_OWNERS.lock().unwrap().remove(&server_id);
            ACTIVE_WS_SERVERS.dec(runtime_id);
        },
    );

    Ok((server_id, bound_port))
}

pub fn ws_server_close(server_id: u64) {
    WS_SERVER_OWNERS.lock().unwrap().remove(&server_id);
    let _ = crate::net_common::shutdown_server(&WS_SERVER_SHUTDOWNS, server_id);
}
