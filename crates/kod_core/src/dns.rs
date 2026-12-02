//! DNS resolution implementation for KodKodJS

use std::net::SocketAddr;

use crate::runtime_state::{
    current_runtime_id, RuntimeId, ScopedCounter, ScopedCounterGuard, ScopedEventQueue,
};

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

static ACTIVE_LOOKUPS: ScopedCounter = ScopedCounter::new();
static DNS_EVENTS: ScopedEventQueue<DnsLookupEvent> = ScopedEventQueue::new();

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

pub fn start_lookup_async(id: u64, hostname: String, family: u8) {
    let runtime_id = current_runtime_id();
    ACTIVE_LOOKUPS.inc(runtime_id);
    crate::http::get_runtime().spawn(async move {
        let _guard = ScopedCounterGuard::new(&ACTIVE_LOOKUPS, runtime_id);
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
        DNS_EVENTS.push(runtime_id, ev);
    });
}

pub fn poll_lookup_events() -> String {
    DNS_EVENTS.drain_json(current_runtime_id())
}

pub fn has_pending_lookups() -> bool {
    let runtime_id = current_runtime_id();
    ACTIVE_LOOKUPS.get(runtime_id) > 0 || !DNS_EVENTS.is_empty(runtime_id)
}

pub(crate) fn cleanup_runtime(runtime_id: RuntimeId) {
    DNS_EVENTS.remove_runtime(runtime_id);
    ACTIVE_LOOKUPS.clear(runtime_id);
}
