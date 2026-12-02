# ADR 0001: Per-Runtime Isolation for Asynchronous I/O State and Event Queues

- **Status:** Accepted
- **Date:** 2026-12-02
- **Task:** PLAN.md §4 — Task 7.4

## Context

`kod_core` hosts a shared Tokio runtime (`http::get_runtime()`) whose background tasks produce events for multiple Node-compatible subsystems (`http`, `http2`, `net`, `tls`, `child_process`, `ws`, `dgram`, `dns`, and `worker`).

Previously, each subsystem stored pending events in a single process-global `Mutex<Vec<Event>>` and tracked active handles in process-global atomic counters:

- `__kod_http_poll_requests()` / `__kod_http_poll_client_responses()` drained all events for every running script isolate.
- `__kod_net_poll_events()`, `__kod_tls_poll_events()`, `__kod_child_poll_events()`, `__kod_ws_poll_events()`, `__kod_dgram_poll_events()`, and `__kod_dns_poll_results()` did the same.
- Because `node:worker_threads` spawns a dedicated `kod_core::Runtime` on each worker OS thread (and tests or embeddings can construct concurrent `Runtime` instances), whichever runtime polled first could steal or discard I/O events produced for another runtime, and active-work checks could observe work owned by another isolate.

## Decision

1. **Explicit `RuntimeId` identity per `kod_core::Runtime`:**
   - Each `kod_core::Runtime` receives a unique monotonic `RuntimeId(u64)` at construction.
   - `Runtime::execute_script` installs an RAII thread-local guard (`CurrentRuntimeGuard`) binding `CURRENT_RUNTIME_ID` for the duration of script evaluation, microtask checkpoints, and event-loop steps.
   - Direct Rust unit tests that invoke I/O helpers outside `Runtime::execute_script` fall back to a per-thread ambient ID so existing tests keep working without cross-thread interference during parallel test execution.

2. **Shared per-runtime queue and ownership registry (`runtime_state`):**
   - Provide `ScopedEventQueue<T>` and `ScopedCounter` primitives keyed by `RuntimeId`.
   - Every async producer captures `let runtime_id = runtime_state::current_runtime_id()` at operation initiation (`start_listener`, `send_client_request`, `connect_net_socket`, `spawn_async`, `ws_connect`, `dgram_create`, `start_lookup_async`, etc.) and tags handles/events with that `RuntimeId`.
   - Every `poll_*` and `has_*` entrypoint reads and drains only the entries belonging to `runtime_state::current_runtime_id()`.
   - Also align `worker::PARENT_EVENT_QUEUES` to key by `RuntimeId` so multiple parent `Runtime` instances on the same thread cannot cross-contaminate worker events.

3. **Deterministic teardown on `Runtime::drop`:**
   - `Runtime::drop` invokes per-subsystem cleanup for `self.runtime_id`, draining unpolled events and closing/removing any lingering server shutdown handles or resource entries owned by that runtime.

## Consequences

- Concurrent `Runtime` instances (including `worker_threads` doing concurrent HTTP, TCP, TLS, WebSocket, UDP, DNS, or `child_process` I/O alongside the parent runtime) cannot steal, drop, or misroute each other's events or keep-alive counts.
- Rust unit tests running in parallel threads are also isolated per thread.
- Sets a clean `RuntimeId` foundation for Task 7.5 (per-runtime reactor wakeup notifications instead of polling sleep).
