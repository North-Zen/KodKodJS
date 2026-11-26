# KodKodJS Benchmarks & Gate P0 Evaluation

This directory contains benchmark suites and baseline measurements for the KodKodJS runtime.

---

## 1. Native FFI Call Overhead Benchmark (`Option B`)

Evaluates the boundary crossing cost from JavaScript to native Rust functions in SpiderMonkey.

### How to Run

```bash
./target/release/kod benchmarks/native_call_bench.js
```

### Results (10,000,000 iterations)

| Operation | Total Time (ms) | Latency (ns / call) | Throughput (ops / sec) |
| :--- | :--- | :--- | :--- |
| **Pure JS `add(a, b)`** | 80.39 ms | 8.04 ns | 124.39 M ops/sec |
| **Native `noop()`** | 69.65 ms | 6.97 ns | 143.57 M ops/sec |
| **Native `add(a, b)`** (with arg unboxing) | 436.44 ms | 43.64 ns | 22.91 M ops/sec |

### Key Takeaway
- Pure function call boundary overhead is approximately **~7 nanoseconds**.
- Argument unboxing and `JSVal` packaging adds approximately **~36.6 nanoseconds**.
- Confirms the design choice: lightweight utilities (`node:path`, `node:events`, `node:url`) must remain in JavaScript to allow JIT inlining, whereas CPU/I/O heavy tasks (`crypto`, `zlib`, networking) belong in native Rust where work dwarfs the 43 ns FFI boundary overhead.

---

## 2. Startup Latency & Peak RSS Benchmark (`Option C`)

Compares cold startup time and peak RSS memory between **KodKodJS** (release build) and **Node.js** (`v26.13.1`).

### How to Run

```bash
python3 benchmarks/startup_bench.py
```

### Results (50 iterations per scenario)

| Runtime & Scenario | Mean (ms) | p50 (ms) | p95 (ms) | p99 (ms) | Peak RSS (MB) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Node.js (empty)** | 69.24 ms | 74.49 ms | 84.07 ms | 99.81 ms | 42.67 MB |
| **KodKodJS (empty)** | **31.56 ms** | **33.24 ms** | **37.85 ms** | **39.71 ms** | 42.68 MB |
| **Node.js (`hello.js`)** | 80.52 ms | 84.70 ms | 95.18 ms | 101.54 ms | 45.18 MB |
| **KodKodJS (`hello.js`)** | **34.87 ms** | **34.05 ms** | **41.55 ms** | **56.48 ms** | 45.18 MB |

### Key Takeaway
- KodKodJS cold startup is **2.2x to 2.3x faster** than Node.js.
- Peak resident memory (RSS) is essentially identical (~42 MB).

---

## 3. Event Loop & Asynchronous Timers (`Option A`)

Demonstrates event loop execution for asynchronous operations.

### How to Run

```bash
./target/release/kod examples/async_demo.js
```

### Output

```text
1. Starting synchronous code
Entering event loop...
2. Timeout 10ms executed!
3. Nested timeout 20ms executed!
4. Timeout 100ms executed!
```
