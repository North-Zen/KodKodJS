//! KodKodJS Concurrency Auto-Tuning Subsystem
//!
//! Handles adaptive threadpool allocation per workload class, container memory
//! awareness (cgroups), and event-loop lag load shedding.

pub mod governor;
pub mod load_shedder;
pub mod pools;
pub mod supervisor;

pub use governor::HeapGovernor;
pub use load_shedder::LoadShedder;
pub use pools::{AdaptivePool, WorkloadClass};
pub use supervisor::{ConcurrencySupervisor, TunerMetrics};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn load_shedder_sheds_above_threshold() {
        let shedder = LoadShedder::new(Duration::from_millis(50));
        assert_eq!(shedder.threshold(), Duration::from_millis(50));
        assert!(!shedder.should_shed(Duration::from_millis(10)));
        assert!(!shedder.should_shed(Duration::from_millis(50)));
        assert!(shedder.should_shed(Duration::from_millis(51)));
        assert_eq!(shedder.rejected_requests(), 1);
    }

    #[test]
    fn supervisor_tracks_requests_and_lag_ema() {
        let sup = ConcurrencySupervisor::new(1024 * 1024);
        sup.record_request_start();
        sup.record_request_start();
        sup.record_request_end();
        sup.record_request_shed();
        sup.record_tick(Duration::from_millis(10));

        let m = sup.metrics();
        assert_eq!(m.total_requests, 2);
        assert_eq!(m.active_requests, 1);
        assert_eq!(m.rejected_requests, 1);
        assert_eq!(m.event_loop_ticks, 1);
        assert_eq!(m.heap_limit_bytes, 1024 * 1024);
        assert!((m.event_loop_lag_ms - 2.0).abs() < 0.05);
    }

    #[test]
    fn adaptive_pool_and_governor_defaults() {
        let pool = AdaptivePool::new(WorkloadClass::BlockingIo, 2, 16);
        assert_eq!(pool.class(), WorkloadClass::BlockingIo);
        assert_eq!(pool.min_threads(), 2);
        assert_eq!(pool.max_threads(), 16);
        assert_eq!(pool.current_threads(), 2);

        let _gov = HeapGovernor::detect();
    }
}
