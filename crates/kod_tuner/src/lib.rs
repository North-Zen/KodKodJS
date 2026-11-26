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
