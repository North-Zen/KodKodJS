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
│   ├── kod_core/           # SpiderMonkey engine bindings, isolate lifecycle, event loop
│   │   └── src/
│   │       ├── lib.rs      # Runtime core, JS globals, module loader & event loop
│   │       ├── esm.rs      # ES Modules (.mjs, import.meta, dynamic import, TLA)
│   │       ├── ts.rs       # TypeScript/JSX transpilation via oxc
│   │       ├── bundler.rs  # Built-in bundler (`kod build`)
│   │       ├── pkg.rs      # Package manager (`kod install` / `kod add`)
│   │       ├── napi.rs     # Node-API (N-API) C ABI & `.node` addon loader
│   │       ├── http.rs     # HTTP/1.1 & HTTP/2 client/server & fetch
│   │       ├── tls.rs      # TLS/HTTPS support (rustls)
│   │       ├── ws.rs       # WebSocket client & server
│   │       ├── net.rs      # TCP sockets (`node:net`)
│   │       ├── dgram.rs    # UDP sockets (`node:dgram`)
│   │       ├── dns.rs      # DNS resolution (`node:dns`)
│   │       ├── zlib.rs     # Compression (`node:zlib`)
│   │       ├── crypto.rs   # Node & Web Crypto (`node:crypto`, `crypto.subtle`)
│   │       ├── sqlite.rs   # Built-in SQLite (`bun:sqlite` / `node:sqlite`)
│   │       ├── child_process.rs  # Subprocess spawning & IPC
│   │       └── worker.rs   # Worker threads (`worker_threads`)
│   ├── kod_tuner/          # Concurrency auto-tuner (adaptive pools, cgroup governor, load shedder)
│   └── kod_compat/         # Node.js compatibility layer (`node:*` APIs)
├── js/                     # Core JavaScript built-ins (`node:path`, `node:events`, `node:url`, etc.)
├── examples/               # Smoke tests, integration suites, N-API & framework tests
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

## CLI Usage

```bash
# Run a JavaScript or TypeScript file
kod <file.js|ts>

# Start interactive REPL
kod

# Evaluate inline script
kod -e "console.log(1 + 2)"

# Load environment variables from a .env file
kod --env-file=.env app.ts

# Enable multi-worker SO_REUSEPORT clustering
kod --workers auto server.js
kod --workers 4 server.js

# Run tests (*.test.js / *.test.ts)
kod test [path]

# Bundle for production
kod build <entry> [--outfile <out>]

# Install packages from package.json or add a dependency
kod install
kod add <package>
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
