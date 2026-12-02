//! Container- and hardware-aware Tokio worker thread sizing.
//!
//! Computes startup I/O threadpool sizing from host parallelism and optional
//! Linux cgroup v2 CPU quota (fixed after runtime initialization; does not
//! dynamically resize OS threads).

use std::fs;
use std::path::Path;

const DEFAULT_IO_THREADS: usize = 4;
const MAX_IO_THREADS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolSizing {
    pub host_cpus: usize,
    pub cgroup_cpu_quota: Option<usize>,
    pub io_worker_threads: usize,
}

impl PoolSizing {
    pub fn detect() -> Self {
        let host_cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(DEFAULT_IO_THREADS);
        Self::detect_from_cgroup(host_cpus, Path::new("/sys/fs/cgroup/cpu.max"))
    }

    pub fn detect_from_cgroup(host_cpus: usize, cgroup_v2_cpu_max: &Path) -> Self {
        let host = host_cpus.max(1);
        let cgroup_cpu_quota = parse_cgroup_v2_cpu_max(cgroup_v2_cpu_max);
        let effective = match cgroup_cpu_quota {
            Some(quota) => host.min(quota),
            None => host,
        };
        Self {
            host_cpus: host,
            cgroup_cpu_quota,
            io_worker_threads: effective.clamp(1, MAX_IO_THREADS),
        }
    }
}

fn parse_cgroup_v2_cpu_max(path: &Path) -> Option<usize> {
    let content = fs::read_to_string(path).ok()?;
    let mut parts = content.split_whitespace();
    let quota_str = parts.next()?;
    let period_str = parts.next()?;
    if quota_str == "max" {
        return None;
    }
    let quota: usize = quota_str.parse().ok()?;
    let period: usize = period_str.parse().ok()?;
    if period == 0 || quota == 0 {
        return None;
    }
    Some(quota.div_ceil(period))
}
