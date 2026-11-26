<p align="center">
  <img width="666" height="208" alt="image" src="https://github.com/user-attachments/assets/6ad58da1-91ba-44cb-b37c-d1af02c85a80" />
</p>

# KodKodJS

> **Self-Tuning JavaScript Runtime powered by SpiderMonkey and Rust.**

KodKodJS is a Node-compatible JavaScript runtime built in Rust on top of Mozilla's SpiderMonkey engine. Instead of competing purely on raw engine micro-benchmarks against V8 or JavaScriptCore, KodKodJS focuses on **automated runtime concurrency** that tunes itself out of the box with zero manual configuration.

---

## Key Features

- **Adaptive Threadpools per Workload Class**: Dedicated pools for blocking I/O, CPU-intensive tasks (`crypto`, `zlib`), and DNS resolution to eliminate queue starvation.
- **Automatic Multi-Worker Scaling**: Shared-nothing multi-core HTTP scaling without needing manual `cluster` or `worker_threads` setup.
- **Container-Aware Heap Governor**: Automatically detects cgroup v1/v2 memory limits and manages heap boundaries to prevent OOM kills.
- **Event Loop Lag Load Shedding**: Monitors scheduled latency lag and sheds excess load (fast HTTP 503) to guarantee p99 tail latency under extreme load.
- **Single Static Binary**: CLI executable `kod` (`kod main.js`).

---

## Repository Architecture

Following standard modern runtime engineering conventions (such as Deno and Servo), the SpiderMonkey C++ engine source is managed via Rust bindings (`mozjs`) and external build scripts rather than committing gigabytes of C++ engine code into git history.

The codebase is organized as a Cargo workspace:

```text
KodKodJS/
├── Cargo.toml              # Workspace root definition
├── crates/
│   ├── kod_cli/            # Binary crate: CLI entrypoint `kod`, flags & REPL
│   ├── kod_core/           # SpiderMonkey engine bindings, isolate lifecycle, JS context
│   ├── kod_tuner/          # Concurrency auto-tuner (adaptive pools, cgroup governor, load shedder)
│   └── kod_compat/         # Node.js compatibility layer (node:* APIs, Node-API / N-API)
├── js/                     # Core JavaScript built-ins (node:path, node:events, node:url)
├── tests/                  # Integration and Node.js test suite compatibility
├── benchmarks/             # Concurrency and latency benchmark suites
└── assets/                 # Branding assets
```

---

## Building from Source

### Prerequisites

- **Rust toolchain** (stable 1.80+ or latest)
- **Clang / LLVM** & **Python 3** (required for SpiderMonkey / `mozjs` native compilation)

### Build Commands

```bash
# Clone the repository
git clone git@github.com:North-Zen/KodKodJS.git
cd KodKodJS

# Check workspace compilation
cargo check

# Build release binary
cargo build --release

# Run KodKodJS
./target/release/kod main.js
```

---

## Research & Design Specifications

Comprehensive research documentation, design rationales, hypothesis falsification plans (H1–H6), and evaluation criteria are maintained in the **ARCHMAGE** knowledge repository (`codedhims/Atelier/RND/KodKodJS/README.md`).

---

## License

Licensed under either of:
- Apache License, Version 2.0
- MIT License
at your option.
