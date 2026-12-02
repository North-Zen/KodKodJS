//! DNS resolution implementation for KodKodJS

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

#[derive(serde::Serialize, Debug, Clone)]
pub struct DnsLookupEntry {
    pub address: String,
    pub family: u8,
}

#[derive(serde::Serialize, Debug, Clone)]
pub struct DnsLookupEvent {
    pub id: u64,
    pub entries: Option<Vec<DnsLookupEntry>>,
    pub error: Option<String>,
}

static ACTIVE_LOOKUPS: AtomicU64 = AtomicU64::new(0);
static DNS_EVENTS: LazyLock<Mutex<Vec<DnsLookupEvent>>> = LazyLock::new(|| Mutex::new(Vec::new()));

async fn perform_lookup(hostname: &str, family: u8) -> Result<Vec<DnsLookupEntry>, String> {
    let host_port = if hostname.contains(':') && !hostname.starts_with('[') {
        format!("[{}]:0", hostname)
    } else {
        format!("{}:0", hostname)
    };

    let addrs: Vec<SocketAddr> = match tokio::net::lookup_host(&host_port).await {
        Ok(iter) => iter.collect(),
        Err(e) => return Err(format!("{}: getaddrinfo {}", e, hostname)),
    };

    if addrs.is_empty() {
        return Err(format!("ENOTFOUND: getaddrinfo ENOTFOUND {}", hostname));
    }

    let mut entries = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for addr in addrs {
        let ip = addr.ip();
        let ip_family = if ip.is_ipv4() { 4 } else { 6 };
        if family == 0 || family == ip_family {
            let s = ip.to_string();
            if seen.insert(s.clone()) {
                entries.push(DnsLookupEntry {
                    address: s,
                    family: ip_family,
                });
            }
        }
    }

    if entries.is_empty() {
        return Err(format!(
            "ENODATA: dns lookup returned no results for family {}",
            family
        ));
    }

    Ok(entries)
}

pub fn lookup_sync(hostname: &str, family: u8) -> Result<Vec<DnsLookupEntry>, String> {
    crate::http::get_runtime().block_on(perform_lookup(hostname, family))
}

struct LookupGuard;
impl Drop for LookupGuard {
    fn drop(&mut self) {
        ACTIVE_LOOKUPS.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn start_lookup_async(id: u64, hostname: String, family: u8) {
    ACTIVE_LOOKUPS.fetch_add(1, Ordering::SeqCst);
    crate::http::get_runtime().spawn(async move {
        let _guard = LookupGuard;
        let ev = match perform_lookup(&hostname, family).await {
            Ok(entries) => DnsLookupEvent {
                id,
                entries: Some(entries),
                error: None,
            },
            Err(err) => DnsLookupEvent {
                id,
                entries: None,
                error: Some(err),
            },
        };
        DNS_EVENTS.lock().unwrap().push(ev);
    });
}

pub fn poll_lookup_events() -> String {
    let mut q = DNS_EVENTS.lock().unwrap();
    if q.is_empty() {
        "[]".to_string()
    } else {
        let drained: Vec<DnsLookupEvent> = std::mem::take(&mut *q);
        serde_json::to_string(&drained).unwrap_or_else(|_| "[]".to_string())
    }
}

pub fn has_pending_lookups() -> bool {
    ACTIVE_LOOKUPS.load(Ordering::SeqCst) > 0 || !DNS_EVENTS.lock().unwrap().is_empty()
}
