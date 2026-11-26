//! Container-aware heap governor reading Linux cgroups v1 / v2 limits.

use std::fs;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct HeapGovernor {
    pub container_limit_bytes: Option<usize>,
}

impl HeapGovernor {
    pub fn detect() -> Self {
        let mut limit: Option<usize> = None;

        // 1. Try cgroup v2: /sys/fs/cgroup/memory.max
        if let Ok(content) = fs::read_to_string(Path::new("/sys/fs/cgroup/memory.max")) {
            let trimmed = content.trim();
            if trimmed != "max" {
                if let Ok(bytes) = trimmed.parse::<usize>() {
                    limit = Some(bytes);
                }
            }
        }

        // 2. Try cgroup v1: /sys/fs/cgroup/memory/memory.limit_in_bytes
        if limit.is_none() {
            if let Ok(content) =
                fs::read_to_string(Path::new("/sys/fs/cgroup/memory/memory.limit_in_bytes"))
            {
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
}
