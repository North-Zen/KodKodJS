//! UDP (`node:dgram`) networking implementation for KodKodJS using non-blocking `std::net::UdpSocket`.

use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

#[derive(serde::Serialize, Clone, Debug)]
pub struct DgramRinfo {
    pub address: String,
    pub family: String,
    pub port: u16,
    pub size: usize,
}

#[derive(serde::Serialize, Clone, Debug)]
#[serde(tag = "type")]
pub enum DgramEvent {
    #[serde(rename = "message")]
    Message {
        id: u64,
        data_hex: String,
        rinfo: DgramRinfo,
    },
    #[serde(rename = "error")]
    Error { id: u64, error: String },
}

struct DgramSocketEntry {
    runtime_id: crate::runtime_state::RuntimeId,
    is_v6: bool,
    socket: Option<UdpSocket>,
}

static NEXT_DGRAM_ID: AtomicU64 = AtomicU64::new(1);
static DGRAM_SOCKETS: LazyLock<Mutex<HashMap<u64, DgramSocketEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn resolve_addr(host: &str, port: u16, is_v6: bool) -> Result<SocketAddr, String> {
    let normalized_host = if host.is_empty() {
        if is_v6 {
            "::"
        } else {
            "0.0.0.0"
        }
    } else if host == "localhost" {
        if is_v6 {
            "::1"
        } else {
            "127.0.0.1"
        }
    } else {
        host
    };
    let addr_str = if normalized_host.contains(':') && !normalized_host.starts_with('[') {
        format!("[{}]:{}", normalized_host, port)
    } else {
        format!("{}:{}", normalized_host, port)
    };
    addr_str
        .to_socket_addrs()
        .map_err(|e| format!("Failed to resolve {}: {}", addr_str, e))?
        .next()
        .ok_or_else(|| format!("No address resolved for {}", addr_str))
}

fn addr_to_rinfo(addr: SocketAddr, size: usize) -> DgramRinfo {
    DgramRinfo {
        address: addr.ip().to_string(),
        family: if addr.is_ipv6() {
            "IPv6".to_string()
        } else {
            "IPv4".to_string()
        },
        port: addr.port(),
        size,
    }
}

pub fn dgram_create(type_str: &str) -> u64 {
    let id = NEXT_DGRAM_ID.fetch_add(1, Ordering::SeqCst);
    let runtime_id = crate::runtime_state::current_runtime_id();
    let is_v6 = type_str.eq_ignore_ascii_case("udp6");
    DGRAM_SOCKETS.lock().unwrap().insert(
        id,
        DgramSocketEntry {
            runtime_id,
            is_v6,
            socket: None,
        },
    );
    id
}

pub fn dgram_bind(id: u64, port: u16, host: &str) -> String {
    let mut map = DGRAM_SOCKETS.lock().unwrap();
    let Some(entry) = map.get_mut(&id) else {
        return serde_json::json!({ "ok": false, "error": "Socket not found" }).to_string();
    };
    let addr = match resolve_addr(host, port, entry.is_v6) {
        Ok(a) => a,
        Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
    };
    let sock = match UdpSocket::bind(addr) {
        Ok(s) => s,
        Err(e) => return serde_json::json!({ "ok": false, "error": e.to_string() }).to_string(),
    };
    if let Err(e) = sock.set_nonblocking(true) {
        return serde_json::json!({ "ok": false, "error": e.to_string() }).to_string();
    }
    let local = match sock.local_addr() {
        Ok(a) => addr_to_rinfo(a, 0),
        Err(e) => return serde_json::json!({ "ok": false, "error": e.to_string() }).to_string(),
    };
    entry.socket = Some(sock);
    serde_json::json!({
        "ok": true,
        "address": local.address,
        "family": local.family,
        "port": local.port,
    })
    .to_string()
}

pub fn dgram_send(id: u64, data_hex: &str, port: u16, host: &str) -> String {
    let bytes = match hex::decode(data_hex) {
        Ok(b) => b,
        Err(e) => {
            return serde_json::json!({ "ok": false, "error": format!("Invalid hex: {}", e) })
                .to_string()
        }
    };
    let mut map = DGRAM_SOCKETS.lock().unwrap();
    let Some(entry) = map.get_mut(&id) else {
        return serde_json::json!({ "ok": false, "error": "Socket not found" }).to_string();
    };

    if entry.socket.is_none() {
        let auto_addr = if entry.is_v6 { "[::]:0" } else { "0.0.0.0:0" };
        let sock = match UdpSocket::bind(auto_addr) {
            Ok(s) => s,
            Err(e) => {
                return serde_json::json!({ "ok": false, "error": e.to_string() }).to_string()
            }
        };
        if let Err(e) = sock.set_nonblocking(true) {
            return serde_json::json!({ "ok": false, "error": e.to_string() }).to_string();
        }
        entry.socket = Some(sock);
    }

    let target = match resolve_addr(host, port, entry.is_v6) {
        Ok(a) => a,
        Err(e) => return serde_json::json!({ "ok": false, "error": e }).to_string(),
    };

    let sock = entry.socket.as_ref().unwrap();
    match sock.send_to(&bytes, target) {
        Ok(sent) => serde_json::json!({ "ok": true, "bytes": sent }).to_string(),
        Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }).to_string(),
    }
}

pub fn dgram_address(id: u64) -> String {
    let map = DGRAM_SOCKETS.lock().unwrap();
    let Some(entry) = map.get(&id) else {
        return serde_json::json!({ "ok": false, "error": "Socket not found" }).to_string();
    };
    let Some(sock) = entry.socket.as_ref() else {
        return serde_json::json!({ "ok": false, "error": "Socket is not bound" }).to_string();
    };
    match sock.local_addr() {
        Ok(a) => {
            let r = addr_to_rinfo(a, 0);
            serde_json::json!({
                "ok": true,
                "address": r.address,
                "family": r.family,
                "port": r.port,
            })
            .to_string()
        }
        Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }).to_string(),
    }
}

pub fn dgram_close(id: u64) -> bool {
    DGRAM_SOCKETS.lock().unwrap().remove(&id).is_some()
}

pub fn dgram_poll_events() -> String {
    let runtime_id = crate::runtime_state::current_runtime_id();
    let map = DGRAM_SOCKETS.lock().unwrap();
    if map.is_empty() {
        return "[]".to_string();
    }
    let mut events = Vec::new();
    let mut buf = [0u8; 65535];
    for (&id, entry) in map.iter() {
        if entry.runtime_id != runtime_id {
            continue;
        }
        let Some(sock) = entry.socket.as_ref() else {
            continue;
        };
        for _ in 0..64 {
            match sock.recv_from(&mut buf) {
                Ok((n, peer)) => {
                    events.push(DgramEvent::Message {
                        id,
                        data_hex: hex::encode(&buf[..n]),
                        rinfo: addr_to_rinfo(peer, n),
                    });
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    events.push(DgramEvent::Error {
                        id,
                        error: e.to_string(),
                    });
                    break;
                }
            }
        }
    }
    if events.is_empty() {
        "[]".to_string()
    } else {
        serde_json::to_string(&events).unwrap_or_else(|_| "[]".to_string())
    }
}

pub(crate) fn cleanup_runtime(runtime_id: crate::runtime_state::RuntimeId) {
    DGRAM_SOCKETS
        .lock()
        .unwrap()
        .retain(|_, entry| entry.runtime_id != runtime_id);
}
