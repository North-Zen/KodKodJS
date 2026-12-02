//! Event-loop lag load shedding with dual-threshold hysteresis to prevent oscillation.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

#[derive(Debug)]
pub struct LoadShedder {
    enter_threshold: Duration,
    exit_threshold: Duration,
    shedding: AtomicBool,
    rejected_count: AtomicU64,
}

impl LoadShedder {
    pub fn new(threshold: Duration) -> Self {
        Self::with_hysteresis(threshold, threshold / 2)
    }

    pub fn with_hysteresis(enter_threshold: Duration, exit_threshold: Duration) -> Self {
        Self {
            enter_threshold,
            exit_threshold: exit_threshold.min(enter_threshold),
            shedding: AtomicBool::new(false),
            rejected_count: AtomicU64::new(0),
        }
    }

    pub fn should_shed(&self, current_lag: Duration) -> bool {
        let now_shedding = if self.shedding.load(Ordering::Relaxed) {
            if current_lag < self.exit_threshold {
                self.shedding.store(false, Ordering::Relaxed);
                false
            } else {
                true
            }
        } else if current_lag > self.enter_threshold {
            self.shedding.store(true, Ordering::Relaxed);
            true
        } else {
            false
        };

        if now_shedding {
            self.rejected_count.fetch_add(1, Ordering::Relaxed);
        }
        now_shedding
    }

    pub fn rejected_requests(&self) -> u64 {
        self.rejected_count.load(Ordering::Relaxed)
    }

    pub fn threshold(&self) -> Duration {
        self.enter_threshold
    }

    pub fn exit_threshold(&self) -> Duration {
        self.exit_threshold
    }

    pub fn is_shedding(&self) -> bool {
        self.shedding.load(Ordering::Relaxed)
    }
}
