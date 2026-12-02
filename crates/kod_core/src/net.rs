//! Raw TCP networking implementation for `node:net` in KodKodJS

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

pub(crate) const SOCKET_HIGH_WATER_MARK_BYTES: usize = 16 * 1024;
pub(crate) const SOCKET_HIGH_WATER_MARK_CHUNKS: usize = 128;

pub(crate) enum SocketWriteCmd {
    Data(Vec<u8>),
    Close,
}

#[derive(Clone)]
pub(crate) struct SocketWriter {
    tx: mpsc::UnboundedSender<SocketWriteCmd>,
    pending_bytes: Arc<AtomicUsize>,
    pending_chunks: Arc<AtomicUsize>,
    needs_drain: Arc<AtomicBool>,
}

impl SocketWriter {
    pub(crate) fn send_data(&self, bytes: Vec<u8>) -> bool {
        let len = bytes.len();
        let new_bytes = self.pending_bytes.fetch_add(len, Ordering::SeqCst) + len;
        let new_chunks = self.pending_chunks.fetch_add(1, Ordering::SeqCst) + 1;
        if self.tx.send(SocketWriteCmd::Data(bytes)).is_err() {
            self.pending_bytes.fetch_sub(len, Ordering::SeqCst);
            self.pending_chunks.fetch_sub(1, Ordering::SeqCst);
            return false;
        }
        if new_bytes >= SOCKET_HIGH_WATER_MARK_BYTES || new_chunks >= SOCKET_HIGH_WATER_MARK_CHUNKS
        {
            self.needs_drain.store(true, Ordering::SeqCst);
            return false;
        }
        true
    }

    pub(crate) fn close(&self) {
        let _ = self.tx.send(SocketWriteCmd::Close);
    }
}

pub(crate) fn spawn_socket_writer<W, F>(mut write_half: W, on_drain: F) -> SocketWriter
where
    W: AsyncWriteExt + Unpin + Send + 'static,
    F: Fn() + Send + 'static,
{
    let (tx, mut rx) = mpsc::unbounded_channel::<SocketWriteCmd>();
    let pending_bytes = Arc::new(AtomicUsize::new(0));
    let pending_chunks = Arc::new(AtomicUsize::new(0));
    let needs_drain = Arc::new(AtomicBool::new(false));

    let pb = pending_bytes.clone();
    let pc = pending_chunks.clone();
    let nd = needs_drain.clone();

    crate::http::get_runtime().spawn(async move {
        let mut did_shutdown = false;
        while let Some(cmd) = rx.recv().await {
            match cmd {
                SocketWriteCmd::Close => {
                    let _ = write_half.shutdown().await;
                    did_shutdown = true;
                    break;
                }
                SocketWriteCmd::Data(data) => {
                    let len = data.len();
                    let res = write_half.write_all(&data).await;
                    let _ = write_half.flush().await;
                    let prev_bytes = pb.fetch_sub(len, Ordering::SeqCst);
                    let prev_chunks = pc.fetch_sub(1, Ordering::SeqCst);
                    if res.is_err() {
                        break;
                    }
                    let rem_bytes = prev_bytes.saturating_sub(len);
                    let rem_chunks = prev_chunks.saturating_sub(1);
                    if rem_bytes < SOCKET_HIGH_WATER_MARK_BYTES
                        && rem_chunks < SOCKET_HIGH_WATER_MARK_CHUNKS
                        && nd.swap(false, Ordering::SeqCst)
                    {
                        on_drain();
                    }
                }
            }
        }
        if !did_shutdown {
            let _ = write_half.shutdown().await;
        }
    });

    SocketWriter {
        tx,
        pending_bytes,
        pending_chunks,
        needs_drain,
    }
}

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
    Data { socket_id: u64, data_hex: String },
    #[serde(rename = "drain")]
    Drain { socket_id: u64 },
    #[serde(rename = "close")]
    Close { socket_id: u64 },
    #[serde(rename = "error")]
    Error { socket_id: u64, error: String },
}

static NEXT_SOCKET_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_NET_SERVER_ID: AtomicU64 = AtomicU64::new(1);
static ACTIVE_NET_SERVERS: crate::runtime_state::ScopedCounter =
    crate::runtime_state::ScopedCounter::new();
static ACTIVE_NET_SOCKETS: crate::runtime_state::ScopedCounter =
    crate::runtime_state::ScopedCounter::new();

static NET_EVENTS_QUEUE: crate::runtime_state::ScopedEventQueue<NetEvent> =
    crate::runtime_state::ScopedEventQueue::new();
static SOCKET_WRITERS: LazyLock<Mutex<HashMap<u64, SocketWriter>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NET_SERVER_SHUTDOWNS: LazyLock<crate::net_common::ServerShutdownMap> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NET_SERVER_OWNERS: LazyLock<Mutex<HashMap<u64, crate::runtime_state::RuntimeId>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NET_SERVER_ADDRS: LazyLock<Mutex<HashMap<u64, std::net::SocketAddr>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn push_event(runtime_id: crate::runtime_state::RuntimeId, event: NetEvent) {
    NET_EVENTS_QUEUE.push(runtime_id, event);
}

pub fn poll_net_events() -> String {
    NET_EVENTS_QUEUE.drain_json(crate::runtime_state::current_runtime_id())
}

pub fn has_active_net_work() -> bool {
    let runtime_id = crate::runtime_state::current_runtime_id();
    ACTIVE_NET_SERVERS.get(runtime_id) > 0 || ACTIVE_NET_SOCKETS.get(runtime_id) > 0
}

pub(crate) fn cleanup_runtime(runtime_id: crate::runtime_state::RuntimeId) {
    NET_EVENTS_QUEUE.remove_runtime(runtime_id);
    ACTIVE_NET_SERVERS.clear(runtime_id);
    ACTIVE_NET_SOCKETS.clear(runtime_id);
    let owned: Vec<u64> = NET_SERVER_OWNERS
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(&id, &owner)| (owner == runtime_id).then_some(id))
        .collect();
    for server_id in owned {
        close_net_server(server_id);
    }
}

pub fn start_net_server(port: u16, host: &str) -> Result<u64, String> {
    let runtime_id = crate::runtime_state::current_runtime_id();
    let server_id = NEXT_NET_SERVER_ID.fetch_add(1, Ordering::SeqCst);
    let bound =
        crate::net_common::prepare_tcp_server(port, host, server_id, &NET_SERVER_SHUTDOWNS)?;
    NET_SERVER_ADDRS
        .lock()
        .unwrap()
        .insert(server_id, bound.bound_addr);
    NET_SERVER_OWNERS
        .lock()
        .unwrap()
        .insert(server_id, runtime_id);
    ACTIVE_NET_SERVERS.inc(runtime_id);

    crate::net_common::spawn_tcp_accept_loop(
        crate::http::get_runtime(),
        "Net",
        bound,
        true,
        move |socket, peer_addr| {
            let socket_id = NEXT_SOCKET_ID.fetch_add(1, Ordering::SeqCst);
            ACTIVE_NET_SOCKETS.inc(runtime_id);

            push_event(
                runtime_id,
                NetEvent::Connection {
                    server_id,
                    socket_id,
                    remote_addr: peer_addr.ip().to_string(),
                    remote_port: peer_addr.port(),
                },
            );

            spawn_socket_handlers(runtime_id, socket_id, socket);
        },
        || {},
    );

    Ok(server_id)
}

pub fn connect_net_socket(port: u16, host: &str) -> u64 {
    let runtime_id = crate::runtime_state::current_runtime_id();
    let target_host = if host.is_empty() || host == "localhost" {
        "127.0.0.1"
    } else {
        host
    };
    let addr = format!("{}:{}", target_host, port);
    let socket_id = NEXT_SOCKET_ID.fetch_add(1, Ordering::SeqCst);
    ACTIVE_NET_SOCKETS.inc(runtime_id);

    let rt = crate::http::get_runtime();
    rt.spawn(async move {
        match TcpStream::connect(&addr).await {
            Ok(socket) => {
                push_event(runtime_id, NetEvent::Connect { socket_id });
                spawn_socket_handlers(runtime_id, socket_id, socket);
            }
            Err(e) => {
                push_event(
                    runtime_id,
                    NetEvent::Error {
                        socket_id,
                        error: e.to_string(),
                    },
                );
                push_event(runtime_id, NetEvent::Close { socket_id });
                ACTIVE_NET_SOCKETS.dec(runtime_id);
            }
        }
    });

    socket_id
}

fn spawn_socket_handlers(
    runtime_id: crate::runtime_state::RuntimeId,
    socket_id: u64,
    socket: TcpStream,
) {
    let (mut read_half, write_half) = socket.into_split();
    let writer = spawn_socket_writer(write_half, move || {
        push_event(runtime_id, NetEvent::Drain { socket_id });
    });

    SOCKET_WRITERS.lock().unwrap().insert(socket_id, writer);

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
                    push_event(
                        runtime_id,
                        NetEvent::Data {
                            socket_id,
                            data_hex: hex,
                        },
                    );
                }
                Err(e) => {
                    push_event(
                        runtime_id,
                        NetEvent::Error {
                            socket_id,
                            error: e.to_string(),
                        },
                    );
                    break;
                }
            }
        }

        SOCKET_WRITERS.lock().unwrap().remove(&socket_id);
        ACTIVE_NET_SOCKETS.dec(runtime_id);
        push_event(runtime_id, NetEvent::Close { socket_id });
    });
}

pub fn write_net_socket(socket_id: u64, bytes: Vec<u8>) -> bool {
    let writer = SOCKET_WRITERS.lock().unwrap().get(&socket_id).cloned();
    if let Some(writer) = writer {
        writer.send_data(bytes)
    } else {
        false
    }
}

pub fn close_net_socket(socket_id: u64) {
    let writer = SOCKET_WRITERS.lock().unwrap().get(&socket_id).cloned();
    if let Some(writer) = writer {
        writer.close();
    }
}

pub fn get_net_server_addr(server_id: u64) -> Option<std::net::SocketAddr> {
    NET_SERVER_ADDRS.lock().unwrap().get(&server_id).copied()
}

pub fn close_net_server(server_id: u64) {
    NET_SERVER_ADDRS.lock().unwrap().remove(&server_id);
    let owner = NET_SERVER_OWNERS.lock().unwrap().remove(&server_id);
    if crate::net_common::shutdown_server(&NET_SERVER_SHUTDOWNS, server_id) {
        if let Some(runtime_id) = owner {
            ACTIVE_NET_SERVERS.dec(runtime_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn write_net_socket_queues_all_data_and_reports_backpressure_and_drain() {
        let rt = crate::http::get_runtime();
        let (port, server_task) = rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let task = tokio::spawn(async move {
                let (mut sock, _) = listener.accept().await.unwrap();
                // Pause briefly so client writes queue up against the channel
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                let mut total = 0usize;
                let mut buf = [0u8; 8192];
                loop {
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => total += n,
                    }
                }
                total
            });
            (port, task)
        });

        let socket_id = connect_net_socket(port, "127.0.0.1");
        // Wait for writer to be registered
        for _ in 0..50 {
            if SOCKET_WRITERS.lock().unwrap().contains_key(&socket_id) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(SOCKET_WRITERS.lock().unwrap().contains_key(&socket_id));

        let mut saw_false = false;
        let chunk = vec![b'x'; 256];
        let count = 300usize;
        for _ in 0..count {
            if !write_net_socket(socket_id, chunk.clone()) {
                saw_false = true;
            }
        }
        close_net_socket(socket_id);

        let received = rt.block_on(server_task).unwrap();
        assert_eq!(received, count * 256, "no written bytes may be dropped");
        assert!(
            saw_false,
            "write_net_socket must return false on backpressure"
        );

        // Drain events and check that drain was emitted
        let mut saw_drain = false;
        for _ in 0..50 {
            let raw = poll_net_events();
            if raw.contains("\"type\":\"drain\"") {
                saw_drain = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(saw_drain, "expected NetEvent::Drain after backpressure");
    }
}
