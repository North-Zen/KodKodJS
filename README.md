<p align="center">
  <img src="assets/logo.png" alt="KodKodJS logo" width="560" />
</p>

# KodKodJS

JavaScript Runtime powered by SpiderMonkey and Rust.

---

## Overview

KodKodJS focuses on runtime-level concurrency and resource management for server workloads:

- **Engine**: Mozilla SpiderMonkey (via `mozjs`).
- **Compatibility**: Targets Node.js built-in APIs (`node:*`) and Node-API (N-API).
- **Concurrency & Scheduling**:
  - Class-based threadpools (separate pools for blocking I/O, CPU tasks, and DNS).
  - Multi-worker distribution (`SO_REUSEPORT` / IOCP).
  - Container-aware memory boundaries (cgroups v1/v2).
  - Event loop lag monitoring and load shedding.
- **Binary**: Standalone executable `kod` (`kod <file.js>`).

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

## Runtime Capabilities & Design

- **Module & Language Support**: CommonJS (`require`, `node_modules`, `exports`), ES Modules (`.mjs`, `"type": "module"`, `import.meta.url`, dynamic `import()`, top-level `await`), and native TypeScript/JSX (`.ts`, `.tsx`, `.mts`, `.cts` via `oxc`).
- **Node.js & Native Addons**: Core `node:*` modules (`fs`, `path`, `events`, `buffer`, `http`, `https`, `tls`, `net`, `dgram`, `http2`, `dns`, `crypto`, `zlib`, `stream`, `url`, `child_process`, `worker_threads`, `cluster`, `async_hooks`/`AsyncLocalStorage`, `vm`, `readline`, `perf_hooks`) plus N-API `.node` addon loading (`process.dlopen`).
- **Web / WinterTC & Built-in Tooling**: `fetch`, `WebSocket`, `AbortController`, `Headers`/`Request`/`Response`, `FormData`, `Blob`/`File`, WHATWG Streams, `crypto.subtle`, `bun:sqlite`/`node:sqlite`, `kod test`, `kod build`, and `kod install` / `kod add`.
- **Concurrency & Resource Control**: Isolated threadpools per workload class (I/O, CPU, DNS), `SO_REUSEPORT` multi-worker clustering (`--workers [N|auto]`), cgroup-aware heap limits, and event-loop lag load shedding (HTTP 503).

---

## License

Licensed under either of:
- Apache License, Version 2.0
- MIT License
at your option.
