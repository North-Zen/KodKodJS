# ADR 0002: Event-Driven Reactor Wakeup for the Core Event Loop

- **Status:** Accepted
- **Date:** 2026-12-02
- **Task:** PLAN.md §4 — Task 7.5

## Context

Previously, `kod_core::Runtime::drive_event_loop` drove timers and background I/O using a fixed polling loop:

1. Every iteration compiled and evaluated the strings `"__kod_step_event_loop();"` and `"__kod_has_pending_work();"` via `evaluate_script`.
2. Whenever any async I/O handle (HTTP/HTTPS server, HTTP/2 session, TCP/TLS socket, WebSocket, DNS lookup, `fs` op, `child_process`, `worker_threads`, or N-API async work) was active, `__kod_step_event_loop()` clamped the returned sleep interval to at most 5 ms, and Rust slept unconditionally with `std::thread::sleep(1..=50 ms)`.
3. As a result, an idle runtime waiting on a long-lived server socket, worker inbox, child process, or long timer woke every 5–50 ms to serialize/check empty event queues and re-parse script snippets.

## Decision

1. **Per-Runtime `ReactorWakeup` (`Mutex<bool>` + `Condvar`):**
   - Add a `ReactorWakeup` handle per `RuntimeId` in `runtime_state.rs`.
   - Maintain the lost-wakeup invariant by resetting the pending signal (`take_pending()`) *before* polling JS/Rust event queues, then waiting inside `wait_timeout()` only if no signal arrived while the tick ran.
   - Notify the owning `RuntimeId` automatically inside `ScopedEventQueue::push(...)` and explicitly from background producers (`fs::enqueue_op`, `napi` async work / TSFN producers, and `worker::post_to_worker` / `terminate_worker`).

2. **Direct JS Function Invocation per Tick:**
   - Replace per-tick `evaluate_script("__kod_step_event_loop();")` / `"__kod_has_pending_work();"` script compilation with direct `JS_GetProperty` + `Call` invocations on `globalThis`, avoiding SpiderMonkey parser/compiler churn while keeping dynamic overrides (such as tests hooking `__kod_has_pending_work`) intact.

3. **Full Deadline Waiting Instead of 5 ms / 50 ms Sleep Clamping:**
   - In `js/prelude.js`, return the exact time to the next active timer (or a long reactor-idle timeout when waiting purely on I/O, keeping a 2 ms poll bound only while non-blocking `dgram` UDP sockets are open since `dgram` currently uses `std::net::UdpSocket` without an async reader task).
   - Sleep in `ReactorWakeup::wait_timeout(delay)` until either the next timer deadline elapses or any async I/O completion triggers `notify_runtime(runtime_id)`.

## Consequences

- Idle runtimes with active servers, sockets, workers, child processes, or long timers consume near-zero CPU and avoid unnecessary 5–50 ms wakeup ticks and empty-queue checks.
- Event completions from Tokio tasks, thread pools, workers, and N-API TSFNs wake the owning JS thread immediately instead of waiting up to 5 ms.
- Sub-millisecond timers (`delay < 1 ms`) wait accurately without artificial 1 ms floor clamping.
