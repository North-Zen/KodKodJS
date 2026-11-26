//! Concurrency supervisor monitoring event loop lag, threadpool latencies, and metrics.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

#[derive(serde::Serialize, Debug, Clone, Default)]
pub struct TunerMetrics {
    pub total_requests: u64,
    pub active_requests: u64,
    pub rejected_requests: u64,
    pub event_loop_lag_ms: f64,
    pub event_loop_ticks: u64,
    pub heap_limit_bytes: usize,
}

pub struct ConcurrencySupervisor {
    total_requests: AtomicU64,
    active_requests: AtomicU64,
    rejected_requests: AtomicU64,
    event_loop_ticks: AtomicU64,
    last_lag_ms: Mutex<f64>,
    heap_limit_bytes: usize,
}

impl ConcurrencySupervisor {
    pub fn new(heap_limit_bytes: usize) -> Self {
        Self {
            total_requests: AtomicU64::new(0),
            active_requests: AtomicU64::new(0),
            rejected_requests: AtomicU64::new(0),
            event_loop_ticks: AtomicU64::new(0),
            last_lag_ms: Mutex::new(0.0),
            heap_limit_bytes,
        }
    }

    pub fn record_request_start(&self) {
        self.total_requests.fetch_add(1, Ordering::Relaxed);
        self.active_requests.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_request_end(&self) {
        self.active_requests.fetch_sub(1, Ordering::Relaxed);
    }

    pub fn record_request_shed(&self) {
        self.rejected_requests.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_tick(&self, lag: Duration) {
        self.event_loop_ticks.fetch_add(1, Ordering::Relaxed);
        let lag_ms = lag.as_secs_f64() * 1000.0;
        let mut guard = self.last_lag_ms.lock().unwrap();
        // Exponential moving average: 0.8 * old + 0.2 * new
        *guard = *guard * 0.8 + lag_ms * 0.2;
    }

    pub fn metrics(&self) -> TunerMetrics {
        let lag = *self.last_lag_ms.lock().unwrap();
        TunerMetrics {
            total_requests: self.total_requests.load(Ordering::Relaxed),
            active_requests: self.active_requests.load(Ordering::Relaxed),
            rejected_requests: self.rejected_requests.load(Ordering::Relaxed),
            event_loop_lag_ms: (lag * 100.0).round() / 100.0,
            event_loop_ticks: self.event_loop_ticks.load(Ordering::Relaxed),
            heap_limit_bytes: self.heap_limit_bytes,
        }
    }
}
