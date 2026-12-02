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

## 2b. Scenario S2: Fixed-rate container run (Linux, cgroup-limited)

`benchmarks/s2_container.py` runs each runtime in a Podman pod limited to
`--memory 128m --cpus 2`, driven by `oha --latency-correction` at a fixed
2000 req/s for 30 s (+5 s warmup), 3 repeats. Memory is read from cgroup v2
(`memory.peak`, `memory.stat`). Same HTTP POST/JSON handler (`s2_app.js`) on both.

| Runtime | idle MiB | peak MiB | p50 ms | p99 ms | p99.9 ms | OOM kills |
|---|---|---|---|---|---|---|
| KodKod (tuner, 4 MiB GC threshold) | 7.0-7.1 | 27.2 / 32.7 / 47.2 | 0.9 | 2.8-5.4 | 5.6-18.1 | 0 |
| Node 24 | 10.8 | 25.7 / 27.4 / 27.0 | 0.53-0.57 | 1.3-1.4 | 2.9-4.1 | 0 |

KodKod GC-threshold matrix (`KOD_GC_MALLOC_THRESHOLD_MB`):

| Threshold | peak MiB | p99 ms | p99.9 ms |
|---|---|---|---|
| 38 (engine default) | 78.1-82.0 | ~1.9 | 10.7-12.2 |
| 16 | 45.6-46.1 | ~2.0 | ~7.6 |
| 4 (tuner default) | 27.3 / 32.3 / 27.4 | 2.6-3.0 | ~5.5 |

**Honest reading:** the 4 MiB threshold cuts KodKod's peak by roughly 2.5-3x versus
the engine default on Linux too, and KodKod is lower at idle (7 vs 10.8 MiB). Under
sustained load, however, KodKod's peak is **not lower** than Node's (27-47 vs ~26-27 MiB)
and its p99 is about 2x higher. Run-to-run variance is notable (one 47 MiB run).
Single workload, single machine; do not generalize.

---

## 2c. Persistent HTTP/1.1 Keep-Alive & S1 Check (Linux x86_64)

Measured on Linux `6.12.118+deb13-cloud-amd64` (`x86_64`, 12 logical CPUs) comparing `kod 0.2.0` (`cargo build --release` with `lto="thin"`, `strip=true`) against `Node v26.13.1` after adding HTTP/1.1 keep-alive, `TCP_NODELAY`, and single-event empty-body dispatch (`benchmarks/keepalive_bench.py`, `benchmarks/s2_app.js`, 20 concurrent persistent connections x 4,000 requests, 300 warmup, 3 trials):

| Variant | Throughput (req/s across 3 trials) | p50 (ms) | p99 (ms) | p99.9 (ms) | VmHWM Peak RSS (MiB) |
| --- | --- | ---: | ---: | ---: | ---: |
| KodKod (before keep-alive, `06748fd`) | 2048.2 / 2085.3 / 2064.0 | 8.43-8.75 | 21.43-24.83 | 30.27-35.07 | 41.7-42.1 |
| KodKod (after keep-alive, `d4f9da4`) | 3605.2 / 3077.2 / 3879.1 | 3.87-4.37 | 18.44-26.38 | 29.76-44.59 | 41.4-46.8 |
| Node.js v26.13.1 | 2238.7 / 2975.0 / 2383.3 | 4.60-6.23 | 26.29-34.23 | 41.16-52.39 | 68.4-71.2 |

On the non-keepalive `benchmarks/s1_bench.py` (`5 trials x 1,000 requests`, `c=25`) on the same Linux host:
- `KodKod (1w)`: `1603.4 ± 263.5 req/s`, `p50=12.93 ms`, `p99=32.22 ms`, `Peak RSS = 35.59 ± 0.25 MiB`
- `KodKod (4w)`: `1603.6 ± 110.4 req/s`, `p50=12.26 ms`, `p99=31.91 ms`, `Peak RSS = 132.12 ± 0.38 MiB`
- `Node.js v26.13.1`: `1403.9 ± 103.8 req/s`, `p50=14.11 ms`, `p99=39.91 ms`, `Peak RSS = 82.43 ± 1.02 MiB`

And on a 12,000-request mixed HTTP/1.1 keep-alive + SQLite + zlib + `setInterval().unref()` + 50 abrupt disconnect soak run, KodKod completed with 0 errors, constant open FD count (`10 -> 10`), `VmHWM = 44.0 MiB`, and clean exit `0` on `SIGTERM`. Note that Podman fixed-rate container S2 (§2b) has not yet been re-run on the keep-alive branch.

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
