//! Event-loop lag load shedding to prevent cascade failure under overload.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[derive(Debug)]
pub struct LoadShedder {
    lag_threshold: Duration,
    rejected_count: AtomicU64,
}

impl LoadShedder {
    pub fn new(threshold: Duration) -> Self {
        Self {
            lag_threshold: threshold,
            rejected_count: AtomicU64::new(0),
        }
    }

    pub fn should_shed(&self, current_lag: Duration) -> bool {
        if current_lag > self.lag_threshold {
            self.rejected_count.fetch_add(1, Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    pub fn rejected_requests(&self) -> u64 {
        self.rejected_count.load(Ordering::Relaxed)
    }

    pub fn threshold(&self) -> Duration {
        self.lag_threshold
    }
}
