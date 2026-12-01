# KodKodJS Benchmarks

This directory contains benchmark scripts for the KodKodJS runtime.

> **Methodology Notice (2026-11-30 audit):** Previously published benchmark numbers were withdrawn pending methodology fixes (see `docs/PLAN.md` Phase 8):
> - `startup_bench.py` used `resource.getrusage(RUSAGE_CHILDREN).ru_maxrss` (cumulative max across child processes rather than per-process RSS) and lacked hardware specs and variance reporting.
> - Re-run and publish reproducible numbers only after Phase 8 fixes.

---

## 1. Native FFI Call Overhead Benchmark

Evaluates the boundary crossing cost from JavaScript to native Rust functions in SpiderMonkey. Requires building with the `bench` feature enabled (`--features bench`) to expose `__kod_bench_noop` and `__kod_bench_add`:

```bash
cargo build --release --features bench
./target/release/kod benchmarks/native_call_bench.js
```

---

## 2. Startup Latency & Peak RSS Benchmark

Compares cold startup time between **KodKodJS** and **Node.js**:

```bash
python3 benchmarks/startup_bench.py
```

*(Results pending per-process RSS measurement fix in Phase 8.)*

---

## 3. Event Loop & Asynchronous Timers

Demonstrates event loop execution for asynchronous operations:

```bash
./target/release/kod examples/async_demo.js
```
