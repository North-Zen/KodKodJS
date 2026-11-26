//! Raw TCP networking implementation for `node:net` in KodKodJS

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

#[derive(serde::Serialize, Clone, Debug)]
#[serde(tag = "type")]
pub enum NetEvent {
    #[serde(rename = "connection")]
    Connection {
        server_id: u64,
        socket_id: u64,
        remote_addr: String,
        remote_port: u16,
    },
    #[serde(rename = "connect")]
    Connect { socket_id: u64 },
    #[serde(rename = "data")]
    Data {
        socket_id: u64,
        data_hex: String,
    },
    #[serde(rename = "close")]
    Close { socket_id: u64 },
    #[serde(rename = "error")]
    Error { socket_id: u64, error: String },
}

static NEXT_SOCKET_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_NET_SERVER_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_NET_SERVERS: AtomicU64 = AtomicU64::new(0);
static ACTIVE_NET_SOCKETS: AtomicU64 = AtomicU64::new(0);

static NET_EVENTS_QUEUE: LazyLock<Mutex<Vec<NetEvent>>> = LazyLock::new(|| Mutex::new(Vec::new()));
static SOCKET_WRITERS: LazyLock<Mutex<HashMap<u64, mpsc::Sender<Vec<u8>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NET_SERVER_SHUTDOWNS: LazyLock<Mutex<HashMap<u64, tokio::sync::broadcast::Sender<()>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn push_event(event: NetEvent) {
    NET_EVENTS_QUEUE.lock().unwrap().push(event);
}

pub fn poll_net_events() -> String {
    let mut q = NET_EVENTS_QUEUE.lock().unwrap();
    if q.is_empty() {
        "[]".to_string()
    } else {
        let drained: Vec<NetEvent> = q.drain(..).collect();
        serde_json::to_string(&drained).unwrap_or_else(|_| "[]".to_string())
    }
}

pub fn has_active_net_work() -> bool {
    ACTIVE_NET_SERVERS.load(Ordering::SeqCst) > 0 || ACTIVE_NET_SOCKETS.load(Ordering::SeqCst) > 0
}

pub fn start_net_server(port: u16, host: &str) -> Result<u64, String> {
    let bind_host = if host.is_empty() || host == "localhost" {
        "127.0.0.1"
    } else {
        host
    };
    let addr_str = format!("{}:{}", bind_host, port);
    let socket_addr: std::net::SocketAddr = addr_str
        .parse()
        .map_err(|e| format!("Invalid address {}: {}", addr_str, e))?;
    let std_listener = crate::http::bind_reuseport_listener(socket_addr).map_err(|e| e.to_string())?;

    let server_id = NEXT_NET_SERVER_ID.fetch_add(1, Ordering::SeqCst);
    ACTIVE_NET_SERVERS.fetch_add(1, Ordering::SeqCst);

    let (shutdown_tx, mut shutdown_rx) = tokio::sync::broadcast::channel(1);
    NET_SERVER_SHUTDOWNS
        .lock()
        .unwrap()
        .insert(server_id, shutdown_tx);

    let rt = crate::http::get_runtime();
    rt.spawn(async move {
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
                        Ok((socket, peer_addr)) => {
                            let socket_id = NEXT_SOCKET_ID.fetch_add(1, Ordering::SeqCst);
                            ACTIVE_NET_SOCKETS.fetch_add(1, Ordering::SeqCst);

                            push_event(NetEvent::Connection {
                                server_id,
                                socket_id,
                                remote_addr: peer_addr.ip().to_string(),
                                remote_port: peer_addr.port(),
                            });

                            spawn_socket_handlers(socket_id, socket);
                        }
                        Err(e) => {
                            tracing::error!("Net listener accept error: {}", e);
                            break;
                        }
                    }
                }
            }
        }
    });

    Ok(server_id)
}

pub fn connect_net_socket(port: u16, host: &str) -> u64 {
    let target_host = if host.is_empty() || host == "localhost" {
        "127.0.0.1"
    } else {
        host
    };
    let addr = format!("{}:{}", target_host, port);
    let socket_id = NEXT_SOCKET_ID.fetch_add(1, Ordering::SeqCst);
    ACTIVE_NET_SOCKETS.fetch_add(1, Ordering::SeqCst);

    let rt = crate::http::get_runtime();
    rt.spawn(async move {
        match TcpStream::connect(&addr).await {
            Ok(socket) => {
                push_event(NetEvent::Connect { socket_id });
                spawn_socket_handlers(socket_id, socket);
            }
            Err(e) => {
                push_event(NetEvent::Error {
                    socket_id,
                    error: e.to_string(),
                });
                push_event(NetEvent::Close { socket_id });
                ACTIVE_NET_SOCKETS.fetch_sub(1, Ordering::SeqCst);
            }
        }
    });

    socket_id
}

fn spawn_socket_handlers(socket_id: u64, socket: TcpStream) {
    let (mut read_half, mut write_half) = socket.into_split();
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(128);

    SOCKET_WRITERS.lock().unwrap().insert(socket_id, tx);

    // Write task
    crate::http::get_runtime().spawn(async move {
        while let Some(data) = rx.recv().await {
            if data.is_empty() {
                // EOF marker
                let _ = write_half.shutdown().await;
                break;
            }
            if write_half.write_all(&data).await.is_err() {
                break;
            }
        }
    });

    // Read task
    crate::http::get_runtime().spawn(async move {
        let mut buf = [0u8; 8192];
        loop {
            match read_half.read(&mut buf).await {
                Ok(0) => {
                    // Closed by peer
                    break;
                }
                Ok(n) => {
                    let hex = crate::zlib::bytes_to_hex(&buf[..n]);
                    push_event(NetEvent::Data {
                        socket_id,
                        data_hex: hex,
                    });
                }
                Err(e) => {
                    push_event(NetEvent::Error {
                        socket_id,
                        error: e.to_string(),
                    });
                    break;
                }
            }
        }

        SOCKET_WRITERS.lock().unwrap().remove(&socket_id);
        ACTIVE_NET_SOCKETS.fetch_sub(1, Ordering::SeqCst);
        push_event(NetEvent::Close { socket_id });
    });
}

pub fn write_net_socket(socket_id: u64, bytes: Vec<u8>) -> bool {
    if let Some(tx) = SOCKET_WRITERS.lock().unwrap().get(&socket_id) {
        let _ = tx.try_send(bytes);
        true
    } else {
        false
    }
}

pub fn close_net_socket(socket_id: u64) {
    if let Some(tx) = SOCKET_WRITERS.lock().unwrap().get(&socket_id) {
        let _ = tx.try_send(Vec::new()); // send EOF marker
    }
}

pub fn close_net_server(server_id: u64) {
    if let Some(tx) = NET_SERVER_SHUTDOWNS.lock().unwrap().remove(&server_id) {
        let _ = tx.send(());
        ACTIVE_NET_SERVERS.fetch_sub(1, Ordering::SeqCst);
    }
}
