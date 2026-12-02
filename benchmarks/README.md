# KodKodJS Benchmarks

This directory contains reproducible benchmark scripts for the KodKodJS runtime.

---

## Methodology & Environment

All published numbers below were measured locally using the scripts in this directory (never `RUSAGE_CHILDREN.ru_maxrss` cumulative accounting):

- **Hardware**: Apple M1 (8 logical CPUs, 16 GiB RAM, `arm64`)
- **Operating System**: macOS (`Darwin 25.5.0`)
- **Runtimes & Build**:
  - `kod 0.2.0` built with `rustc 1.100.1 (2026-11-25)` via `cargo build --release` (default release profile, unstripped `49 MiB` binary)
  - `Node v24.13.0`
- **Startup & Per-Process Peak RSS (`benchmarks/startup_bench.py`)**:
  - `3` warmup runs + `50` measured runs per scenario.
  - Per-process wall-clock duration and per-child Peak RSS collected directly via `os.wait4(pid, 0)` (`rusage.ru_maxrss` bytes on Darwin, KiB on Linux).
  - Reports mean ± 95% CI (`1.96 * stdev / sqrt(N)`), stdev, `p50`/`p95`/`p99`, `min`/`max`.
- **Scenario S1 (`benchmarks/s1_bench.py` + `benchmarks/s1_app.js`)**:
  - Workload: `POST /auth` parsing a JSON payload, reading a salt file via `fs.readFileSync`, computing `crypto.createHash('sha256')`, and generating `crypto.randomUUID()`.
  - `50` warmup requests per server start + `5` independent server trials × `1,000` requests (`concurrency = 25`, Python `ThreadPoolExecutor` + `http.client`).
  - Process-tree RSS sampled every `50 ms` across root + worker PIDs via `pgrep -P` / `ps -o rss=` on Darwin (or `/proc/<pid>/status` `VmRSS`/`VmHWM` on Linux).
- **Known Limitations**:
  - Results are from a single macOS loopback host driven by synchronous Python `http.client` workers (~4k req/s client/loopback regime, which also saturates before `KodKod (4w)` multi-worker scaling shows benefits).
  - Linux container / fixed-rate load generator benchmarks (`wrk2` / `oha`) are tracked separately in `docs/NOTES.md`.

---

## 1. Cold Startup Latency & Per-Process Peak RSS

```bash
cargo build --release
python3 benchmarks/startup_bench.py
```

Measured results (`N = 50`, `3` warmup runs, 2026-12-02):

| Runtime & Scenario | Mean ± 95% CI (ms) | Stdev (ms) | p50 (ms) | p95 (ms) | p99 (ms) | Min / Max (ms) | Peak RSS ± 95% CI (MiB) |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Node.js (empty) | 45.99 ± 0.15 | 0.54 | 45.99 | 46.71 | 46.87 | 44.2 / 46.9 | 41.09 ± 0.02 |
| KodKodJS (empty) | 33.73 ± 0.11 | 0.38 | 33.71 | 34.27 | 34.94 | 32.9 / 34.9 | 17.46 ± 0.01 |
| Node.js (hello.js) | 47.86 ± 0.11 | 0.41 | 47.85 | 48.55 | 48.74 | 46.9 / 48.7 | 42.42 ± 0.02 |
| KodKodJS (hello.js) | 33.75 ± 0.12 | 0.44 | 33.79 | 34.22 | 35.92 | 33.0 / 35.9 | 17.45 ± 0.01 |

---

## 2. Scenario S1: HTTP POST JSON + File Read + SHA-256 + UUID

```bash
cargo build --release
python3 benchmarks/s1_bench.py
```

Measured results (`5` trials × `1,000` requests, `concurrency = 25`, 2026-12-02):

| Runtime | Throughput (Req/s, Mean ± 95% CI) | p50 (ms) | p95 (ms) | p99 (ms) | Peak RSS (MiB, Mean ± 95% CI) | Errors |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: |
| Node.js | 4004.8 ± 61.2 | 5.19 | 10.75 | 13.95 | 69.13 ± 0.14 | 0 / 5000 |
| KodKod (1w) | 4202.6 ± 31.5 | 5.25 | 10.45 | 13.32 | 28.42 ± 0.15 | 0 / 5000 |
| KodKod (4w) | 4019.1 ± 40.9 | 5.56 | 10.85 | 13.63 | 85.40 ± 0.11 | 0 / 5000 |

---

## 3. Native FFI Call Overhead Benchmark

Evaluates the boundary crossing cost from JavaScript to native Rust functions in SpiderMonkey. Requires building with the `bench` feature enabled (`--features bench`) to expose `__kod_bench_noop` and `__kod_bench_add`:

```bash
cargo build --release --features bench
./target/release/kod benchmarks/native_call_bench.js
```

---

## 4. Event Loop & Asynchronous Timers

Demonstrates event loop execution for asynchronous operations:

```bash
./target/release/kod examples/async_demo.js
```
