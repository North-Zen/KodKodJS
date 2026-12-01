//! DNS resolution implementation for KodKodJS

use std::net::SocketAddr;

#[derive(serde::Serialize, Debug, Clone)]
pub struct DnsLookupEntry {
    pub address: String,
    pub family: u8,
}

pub fn lookup_sync(hostname: &str, family: u8) -> Result<Vec<DnsLookupEntry>, String> {
    let rt = crate::http::get_runtime();
    let host_port = if hostname.contains(':') && !hostname.starts_with('[') {
        format!("[{}]:0", hostname)
    } else {
        format!("{}:0", hostname)
    };

    let addrs: Result<Vec<SocketAddr>, std::io::Error> = rt.block_on(async {
        tokio::net::lookup_host(&host_port)
            .await
            .map(|iter| iter.collect())
    });

    let addrs = match addrs {
        Ok(a) if !a.is_empty() => a,
        Ok(_) => return Err(format!("ENOTFOUND: getaddrinfo ENOTFOUND {}", hostname)),
        Err(e) => return Err(format!("{}: getaddrinfo {}", e, hostname)),
    };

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
