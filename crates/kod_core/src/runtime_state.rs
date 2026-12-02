//! Per-runtime identity, scoped event queues, and active-resource counters.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use kod_tuner::{ConcurrencySupervisor, HeapGovernor, LoadShedder};

pub type RuntimeId = u64;

const DEFAULT_LOAD_SHED_THRESHOLD: Duration = Duration::from_millis(200);

static NEXT_RUNTIME_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_AMBIENT_ID: AtomicU64 = AtomicU64::new(1u64 << 62);
static REACTOR_WAKEUPS: Mutex<Option<HashMap<RuntimeId, Arc<ReactorWakeup>>>> = Mutex::new(None);
static RUNTIME_TUNERS: Mutex<Option<HashMap<RuntimeId, Arc<RuntimeTuner>>>> = Mutex::new(None);
static EXIT_CODES: Mutex<Option<HashMap<RuntimeId, i32>>> = Mutex::new(None);

pub fn request_exit(runtime_id: RuntimeId, code: i32) {
    let mut guard = EXIT_CODES.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    map.insert(runtime_id, code);
}

pub fn has_exit_requested(runtime_id: RuntimeId) -> bool {
    let guard = EXIT_CODES.lock().unwrap();
    guard
        .as_ref()
        .is_some_and(|map| map.contains_key(&runtime_id))
}

pub fn take_exit_code(runtime_id: RuntimeId) -> Option<i32> {
    let mut guard = EXIT_CODES.lock().unwrap();
    guard.as_mut().and_then(|map| map.remove(&runtime_id))
}

/// Per-runtime auto-tuner state isolated per `RuntimeId` so workers and concurrent
/// runtimes never pollute each other's metrics or load-shedding decisions.
pub struct RuntimeTuner {
    pub enabled: bool,
    pub supervisor: ConcurrencySupervisor,
    pub load_shedder: LoadShedder,
}

impl RuntimeTuner {
    pub fn new(enabled: bool, heap_limit_bytes: usize) -> Self {
        Self {
            enabled,
            supervisor: ConcurrencySupervisor::new(heap_limit_bytes),
            load_shedder: LoadShedder::new(DEFAULT_LOAD_SHED_THRESHOLD),
        }
    }
}

pub fn register_runtime_tuner(runtime_id: RuntimeId, enabled: bool, heap_limit_bytes: usize) {
    let mut guard = RUNTIME_TUNERS.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    map.insert(
        runtime_id,
        Arc::new(RuntimeTuner::new(enabled, heap_limit_bytes)),
    );
}

pub fn runtime_tuner(runtime_id: RuntimeId) -> Arc<RuntimeTuner> {
    let mut guard = RUNTIME_TUNERS.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    Arc::clone(map.entry(runtime_id).or_insert_with(|| {
        let heap_limit = HeapGovernor::detect().recommended_max_old_space();
        Arc::new(RuntimeTuner::new(true, heap_limit))
    }))
}

pub fn current_runtime_tuner() -> Arc<RuntimeTuner> {
    runtime_tuner(current_runtime_id())
}

pub fn remove_runtime_tuner(runtime_id: RuntimeId) {
    let mut guard = RUNTIME_TUNERS.lock().unwrap();
    if let Some(map) = guard.as_mut() {
        map.remove(&runtime_id);
    }
}

struct WakeupState {
    signaled: bool,
    first_signaled_at: Option<Instant>,
}

/// Per-runtime condvar wakeup signal for event-driven sleeping without 5ms/50ms polling.
pub struct ReactorWakeup {
    state: Mutex<WakeupState>,
    cv: Condvar,
}

impl ReactorWakeup {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(WakeupState {
                signaled: false,
                first_signaled_at: None,
            }),
            cv: Condvar::new(),
        }
    }

    pub fn take_pending(&self) -> Option<Instant> {
        let mut guard = self.state.lock().unwrap();
        guard.signaled = false;
        guard.first_signaled_at.take()
    }

    pub fn notify(&self) {
        let mut guard = self.state.lock().unwrap();
        guard.signaled = true;
        if guard.first_signaled_at.is_none() {
            guard.first_signaled_at = Some(Instant::now());
        }
        self.cv.notify_one();
    }

    pub fn wait_timeout(&self, timeout: Duration) -> Option<Instant> {
        let mut guard = self.state.lock().unwrap();
        if guard.signaled {
            guard.signaled = false;
            return guard.first_signaled_at.take();
        }
        let (mut waited, _) = self
            .cv
            .wait_timeout_while(guard, timeout, |state| !state.signaled)
            .unwrap();
        waited.signaled = false;
        waited.first_signaled_at.take()
    }
}

pub fn register_wakeup(runtime_id: RuntimeId) -> Arc<ReactorWakeup> {
    let mut guard = REACTOR_WAKEUPS.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    Arc::clone(
        map.entry(runtime_id)
            .or_insert_with(|| Arc::new(ReactorWakeup::new())),
    )
}

pub fn notify_runtime(runtime_id: RuntimeId) {
    let target = {
        let guard = REACTOR_WAKEUPS.lock().unwrap();
        guard.as_ref().and_then(|map| map.get(&runtime_id)).cloned()
    };
    if let Some(wakeup) = target {
        wakeup.notify();
    }
}

pub fn remove_wakeup(runtime_id: RuntimeId) {
    let mut guard = REACTOR_WAKEUPS.lock().unwrap();
    if let Some(map) = guard.as_mut() {
        map.remove(&runtime_id);
    }
}

thread_local! {
    static CURRENT_RUNTIME_ID: Cell<RuntimeId> = const { Cell::new(0) };
    static AMBIENT_RUNTIME_ID: Cell<RuntimeId> = const { Cell::new(0) };
}

/// Allocate a unique runtime ID for a `kod_core::Runtime` instance.
pub fn alloc_runtime_id() -> RuntimeId {
    NEXT_RUNTIME_ID.fetch_add(1, Ordering::SeqCst)
}

/// Return the active `RuntimeId`, or a persistent per-thread ambient ID when invoked
/// directly from Rust outside `Runtime::execute_script` (such as unit tests).
pub fn current_runtime_id() -> RuntimeId {
    let active = CURRENT_RUNTIME_ID.with(|c| c.get());
    if active != 0 {
        return active;
    }
    AMBIENT_RUNTIME_ID.with(|c| {
        let existing = c.get();
        if existing != 0 {
            existing
        } else {
            let allocated = NEXT_AMBIENT_ID.fetch_add(1, Ordering::SeqCst);
            c.set(allocated);
            allocated
        }
    })
}

/// RAII guard binding `CURRENT_RUNTIME_ID` for the duration of a `Runtime` execution.
pub struct CurrentRuntimeGuard(RuntimeId);

impl CurrentRuntimeGuard {
    pub fn enter(runtime_id: RuntimeId) -> Self {
        let prev = CURRENT_RUNTIME_ID.with(|cell| cell.replace(runtime_id));
        Self(prev)
    }
}

impl Drop for CurrentRuntimeGuard {
    fn drop(&mut self) {
        CURRENT_RUNTIME_ID.with(|cell| cell.set(self.0));
    }
}

/// Per-runtime event queue keyed by `RuntimeId`.
pub struct ScopedEventQueue<T> {
    queues: Mutex<Option<HashMap<RuntimeId, Vec<T>>>>,
}

impl<T> ScopedEventQueue<T> {
    pub const fn new() -> Self {
        Self {
            queues: Mutex::new(None),
        }
    }

    pub fn push(&self, runtime_id: RuntimeId, item: T) {
        {
            let mut guard = self.queues.lock().unwrap();
            let map = guard.get_or_insert_with(HashMap::new);
            map.entry(runtime_id).or_default().push(item);
        }
        notify_runtime(runtime_id);
    }

    pub fn drain_vec(&self, runtime_id: RuntimeId) -> Vec<T> {
        let mut guard = self.queues.lock().unwrap();
        let Some(map) = guard.as_mut() else {
            return Vec::new();
        };
        map.remove(&runtime_id).unwrap_or_default()
    }

    pub fn drain_json(&self, runtime_id: RuntimeId) -> String
    where
        T: serde::Serialize,
    {
        let items = self.drain_vec(runtime_id);
        if items.is_empty() {
            "[]".to_string()
        } else {
            serde_json::to_string(&items).unwrap_or_else(|_| "[]".to_string())
        }
    }

    pub fn is_empty(&self, runtime_id: RuntimeId) -> bool {
        let guard = self.queues.lock().unwrap();
        guard
            .as_ref()
            .and_then(|map| map.get(&runtime_id))
            .map(|v| v.is_empty())
            .unwrap_or(true)
    }

    #[cfg(test)]
    pub fn with_vec<R>(&self, runtime_id: RuntimeId, f: impl FnOnce(&[T]) -> R) -> R {
        let guard = self.queues.lock().unwrap();
        let slice = guard
            .as_ref()
            .and_then(|map| map.get(&runtime_id))
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        f(slice)
    }

    #[cfg(test)]
    pub fn retain_vec(&self, runtime_id: RuntimeId, mut pred: impl FnMut(&T) -> bool) {
        let mut guard = self.queues.lock().unwrap();
        if let Some(map) = guard.as_mut() {
            if let Some(vec) = map.get_mut(&runtime_id) {
                vec.retain(|item| pred(item));
                if vec.is_empty() {
                    map.remove(&runtime_id);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn drain_matching<U>(
        &self,
        runtime_id: RuntimeId,
        mut matcher: impl FnMut(&T) -> bool,
        mut map_fn: impl FnMut(T) -> U,
    ) -> Vec<U> {
        let mut guard = self.queues.lock().unwrap();
        let Some(map) = guard.as_mut() else {
            return Vec::new();
        };
        let Some(vec) = map.get_mut(&runtime_id) else {
            return Vec::new();
        };
        let mut matched = Vec::new();
        let mut i = 0;
        while i < vec.len() {
            if matcher(&vec[i]) {
                matched.push(map_fn(vec.remove(i)));
            } else {
                i += 1;
            }
        }
        if vec.is_empty() {
            map.remove(&runtime_id);
        }
        matched
    }

    pub fn remove_runtime(&self, runtime_id: RuntimeId) {
        let mut guard = self.queues.lock().unwrap();
        if let Some(map) = guard.as_mut() {
            map.remove(&runtime_id);
        }
    }
}

/// Per-runtime active-work counter keyed by `RuntimeId`.
pub struct ScopedCounter {
    counts: Mutex<Option<HashMap<RuntimeId, u64>>>,
}

impl ScopedCounter {
    pub const fn new() -> Self {
        Self {
            counts: Mutex::new(None),
        }
    }

    pub fn inc(&self, runtime_id: RuntimeId) {
        let mut guard = self.counts.lock().unwrap();
        let map = guard.get_or_insert_with(HashMap::new);
        *map.entry(runtime_id).or_insert(0) += 1;
    }

    pub fn dec(&self, runtime_id: RuntimeId) {
        let mut guard = self.counts.lock().unwrap();
        if let Some(map) = guard.as_mut() {
            if let Some(val) = map.get_mut(&runtime_id) {
                if *val <= 1 {
                    map.remove(&runtime_id);
                } else {
                    *val -= 1;
                }
            }
        }
    }

    pub fn get(&self, runtime_id: RuntimeId) -> u64 {
        let guard = self.counts.lock().unwrap();
        guard
            .as_ref()
            .and_then(|map| map.get(&runtime_id))
            .copied()
            .unwrap_or(0)
    }

    pub fn clear(&self, runtime_id: RuntimeId) {
        let mut guard = self.counts.lock().unwrap();
        if let Some(map) = guard.as_mut() {
            map.remove(&runtime_id);
        }
    }
}

/// RAII guard decrementing a `ScopedCounter` for `runtime_id` on drop.
pub struct ScopedCounterGuard<'a> {
    counter: &'a ScopedCounter,
    runtime_id: RuntimeId,
}

impl<'a> ScopedCounterGuard<'a> {
    pub fn new(counter: &'a ScopedCounter, runtime_id: RuntimeId) -> Self {
        Self {
            counter,
            runtime_id,
        }
    }
}

impl Drop for ScopedCounterGuard<'_> {
    fn drop(&mut self) {
        self.counter.dec(self.runtime_id);
    }
}
