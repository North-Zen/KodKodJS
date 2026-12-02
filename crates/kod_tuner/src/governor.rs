//! Container-aware heap governor reading Linux cgroups v1 / v2 limits.

use std::fs;
use std::path::Path;

const ONE_MIB: usize = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct HeapGovernor {
    pub container_limit_bytes: Option<usize>,
}

impl HeapGovernor {
    pub fn detect() -> Self {
        Self::detect_from_paths(
            Path::new("/sys/fs/cgroup/memory.max"),
            Path::new("/sys/fs/cgroup/memory/memory.limit_in_bytes"),
        )
    }

    pub fn detect_from_paths(cgroup_v2_path: &Path, cgroup_v1_path: &Path) -> Self {
        let mut limit: Option<usize> = None;

        // 1. Try cgroup v2: memory.max
        if let Ok(content) = fs::read_to_string(cgroup_v2_path) {
            let trimmed = content.trim();
            if trimmed != "max" {
                if let Ok(bytes) = trimmed.parse::<usize>() {
                    limit = Some(bytes);
                }
            }
        }

        // 2. Try cgroup v1: memory.limit_in_bytes
        if limit.is_none() {
            if let Ok(content) = fs::read_to_string(cgroup_v1_path) {
                if let Ok(bytes) = content.trim().parse::<usize>() {
                    // Cgroup v1 uses a huge number (~9223372036854771712) for no limit
                    if bytes < 1_000_000_000_000_000 {
                        limit = Some(bytes);
                    }
                }
            }
        }

        Self {
            container_limit_bytes: limit,
        }
    }

    pub fn recommended_max_old_space(&self) -> usize {
        // Leave 25% headroom for Rust runtime, OS stacks, and native buffers
        self.container_limit_bytes
            .map(|limit| (limit as f64 * 0.75) as usize)
            .unwrap_or(2 * 1024 * 1024 * 1024) // Default 2GB on host machines
    }

    /// Resolve the SpiderMonkey `JSGC_MAX_BYTES` limit (`u32`) to apply.
    ///
    /// Explicit `configured_max_bytes` always wins; otherwise the cgroup/default
    /// recommendation is applied when `tuner_enabled` is true.
    pub fn effective_max_heap_bytes(
        &self,
        configured_max_bytes: Option<usize>,
        tuner_enabled: bool,
    ) -> Option<u32> {
        let raw = if let Some(explicit) = configured_max_bytes {
            explicit
        } else if tuner_enabled {
            self.recommended_max_old_space()
        } else {
            return None;
        };
        Some(raw.clamp(ONE_MIB, u32::MAX as usize) as u32)
    }
}
