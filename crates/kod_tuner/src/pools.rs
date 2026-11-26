#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkloadClass {
    BlockingIo,
    CpuBound,
    DnsResolver,
}

pub struct AdaptivePool {
    class: WorkloadClass,
    min_threads: usize,
    max_threads: usize,
    current_threads: usize,
}

impl AdaptivePool {
    pub fn new(class: WorkloadClass, min: usize, max: usize) -> Self {
        Self {
            class,
            min_threads: min,
            max_threads: max,
            current_threads: min,
        }
    }

    pub fn class(&self) -> WorkloadClass {
        self.class
    }

    pub fn min_threads(&self) -> usize {
        self.min_threads
    }

    pub fn max_threads(&self) -> usize {
        self.max_threads
    }

    pub fn current_threads(&self) -> usize {
        self.current_threads
    }
}
