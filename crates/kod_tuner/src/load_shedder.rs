//! Event-loop lag load shedding to prevent cascade failure under overload.

use std::time::Duration;

pub struct LoadShedder {
    lag_threshold: Duration,
}

impl LoadShedder {
    pub fn new(threshold: Duration) -> Self {
        Self {
            lag_threshold: threshold,
        }
    }

    pub fn should_shed(&self, current_lag: Duration) -> bool {
        current_lag > self.lag_threshold
    }
}
