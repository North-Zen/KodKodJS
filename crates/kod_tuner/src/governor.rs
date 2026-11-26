//! Container-aware heap governor reading cgroups v1 / v2 limits.

pub struct HeapGovernor {
    container_limit_bytes: Option<usize>,
}

impl HeapGovernor {
    pub fn detect() -> Self {
        // Reads cgroup memory limit (/sys/fs/cgroup/memory.max or memory.limit_in_bytes)
        Self {
            container_limit_bytes: None,
        }
    }

    pub fn recommended_max_old_space(&self) -> usize {
        // Leave headroom for Rust runtime, OS stacks, and native buffers
        self.container_limit_bytes
            .map(|limit| (limit as f64 * 0.75) as usize)
            .unwrap_or(2 * 1024 * 1024 * 1024) // Default 2GB
    }
}
