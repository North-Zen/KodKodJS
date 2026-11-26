//! Concurrency supervisor monitoring event loop lag and threadpool latencies.

use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct TunerMetrics {
    pub active_workers: usize,
    pub io_pool_size: usize,
    pub cpu_pool_size: usize,
    pub dns_pool_size: usize,
    pub event_loop_lag: Duration,
    pub rejected_requests: u64,
}
