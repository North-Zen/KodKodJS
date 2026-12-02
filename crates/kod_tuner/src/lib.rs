//! KodKodJS Concurrency Tuner Subsystem
//!
//! Handles container- and hardware-aware sizing (cgroups CPU/memory),
//! per-runtime event-loop lag telemetry, and hysteresis-based HTTP load shedding.

pub mod governor;
pub mod load_shedder;
pub mod pools;
pub mod supervisor;

pub use governor::{
    effective_gc_malloc_threshold_mb, HeapGovernor, DEFAULT_GC_MALLOC_THRESHOLD_MB,
};
pub use load_shedder::LoadShedder;
pub use pools::PoolSizing;
pub use supervisor::{ConcurrencySupervisor, TunerMetrics};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn gc_malloc_threshold_policy() {
        assert_eq!(
            effective_gc_malloc_threshold_mb(None, true),
            Some(DEFAULT_GC_MALLOC_THRESHOLD_MB)
        );
        assert_eq!(effective_gc_malloc_threshold_mb(None, false), None);
        assert_eq!(effective_gc_malloc_threshold_mb(Some(16), false), Some(16));
        assert_eq!(effective_gc_malloc_threshold_mb(Some(0), true), Some(1));
    }

    #[test]
    fn load_shedder_sheds_above_threshold_with_hysteresis() {
        let shedder = LoadShedder::new(Duration::from_millis(50));
        assert_eq!(shedder.threshold(), Duration::from_millis(50));
        assert_eq!(shedder.exit_threshold(), Duration::from_millis(25));
        assert!(!shedder.is_shedding());

        assert!(!shedder.should_shed(Duration::from_millis(10)));
        assert!(!shedder.should_shed(Duration::from_millis(50)));

        // Cross high watermark -> enters shedding state
        assert!(shedder.should_shed(Duration::from_millis(51)));
        assert!(shedder.is_shedding());

        // Remains shedding inside hysteresis band [25ms, 50ms]
        assert!(shedder.should_shed(Duration::from_millis(45)));
        assert!(shedder.should_shed(Duration::from_millis(25)));
        assert!(shedder.is_shedding());

        // Drops below low watermark -> exits shedding state
        assert!(!shedder.should_shed(Duration::from_millis(24)));
        assert!(!shedder.is_shedding());

        // Stays non-shedding inside band until exceeding enter threshold again
        assert!(!shedder.should_shed(Duration::from_millis(45)));
        assert_eq!(shedder.rejected_requests(), 3);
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
    fn pool_sizing_respects_host_cpus_and_cgroup_quota() {
        let dir = std::env::temp_dir().join(format!(
            "kod_tuner_cpu_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let cpu_max = dir.join("cpu.max");

        // Unconstrained cgroup ("max") clamps host CPUs to [1, 16]
        std::fs::write(&cpu_max, "max 100000\n").expect("write cpu.max");
        let host_cap = PoolSizing::detect_from_cgroup(32, &cpu_max);
        assert_eq!(host_cap.cgroup_cpu_quota, None);
        assert_eq!(host_cap.io_worker_threads, 16);

        // 2-vCPU cgroup quota overrides higher host CPU count
        std::fs::write(&cpu_max, "200000 100000\n").expect("write cpu.max 2");
        let two_vcpu = PoolSizing::detect_from_cgroup(8, &cpu_max);
        assert_eq!(two_vcpu.cgroup_cpu_quota, Some(2));
        assert_eq!(two_vcpu.io_worker_threads, 2);

        // Fractional 0.5-vCPU cgroup rounds up to 1 worker thread
        std::fs::write(&cpu_max, "50000 100000\n").expect("write cpu.max 0.5");
        let half_vcpu = PoolSizing::detect_from_cgroup(8, &cpu_max);
        assert_eq!(half_vcpu.cgroup_cpu_quota, Some(1));
        assert_eq!(half_vcpu.io_worker_threads, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn heap_governor_detects_cgroup_limits_and_resolves_cap() {
        let dir = std::env::temp_dir().join(format!(
            "kod_tuner_cgroup_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("create temp cgroup dir");
        let v2 = dir.join("memory.max");
        let v1 = dir.join("memory.limit_in_bytes");

        // cgroup v2 explicit limit wins and reserves 25% headroom
        std::fs::write(&v2, "536870912\n").expect("write v2 limit");
        std::fs::write(&v1, "1073741824\n").expect("write v1 limit");
        let gov_v2 = HeapGovernor::detect_from_paths(&v2, &v1);
        assert_eq!(gov_v2.container_limit_bytes, Some(536_870_912));
        assert_eq!(gov_v2.recommended_max_old_space(), 402_653_184);
        assert_eq!(
            gov_v2.effective_max_heap_bytes(None, true),
            Some(402_653_184)
        );
        assert_eq!(gov_v2.effective_max_heap_bytes(None, false), None);

        // cgroup v2 "max" falls back to v1 limit
        std::fs::write(&v2, "max\n").expect("write v2 max");
        let gov_v1 = HeapGovernor::detect_from_paths(&v2, &v1);
        assert_eq!(gov_v1.container_limit_bytes, Some(1_073_741_824));
        assert_eq!(gov_v1.recommended_max_old_space(), 805_306_368);

        // Explicit override wins over both cgroup limit and tuner=false, clamped to [1 MiB, u32::MAX]
        assert_eq!(
            gov_v1.effective_max_heap_bytes(Some(64 * 1024 * 1024), false),
            Some(64 * 1024 * 1024)
        );
        assert_eq!(
            gov_v1.effective_max_heap_bytes(Some(1024), true),
            Some(1024 * 1024)
        );
        assert_eq!(
            gov_v1.effective_max_heap_bytes(Some(usize::MAX), true),
            Some(u32::MAX)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
