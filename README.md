<p align="center">
  <img src="assets/logo.png" alt="KodKodJS logo" width="560" />
</p>

# KodKodJS

JavaScript Runtime powered by SpiderMonkey and Rust.

---

## Overview

KodKodJS is an **experimental, pre-1.0** JavaScript runtime. It is not a drop-in replacement for Node.js or Bun; see [Module Status](#module-status) for what works today.

- **Engine**: Mozilla SpiderMonkey (via `mozjs`).
- **Compatibility**: Implements a partial subset of Node.js built-in APIs (`node:*`) and an experimental subset of Node-API (N-API).
- **Concurrency & Scheduling** (experimental):
  - Multi-worker distribution (`SO_REUSEPORT` / IOCP).
  - cgroup v1/v2 memory detection (reported via `--stats`; not yet applied as a heap limit).
  - Event loop lag measurement and HTTP/1 load shedding.
  - Adaptive pool sizing is not implemented yet.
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
./target/release/kod examples/hello.js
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

## Runtime Capabilities & Status

> **Status notice:** KodKodJS is **experimental / pre-1.0**. Do not treat it as drop-in Node.js or Bun parity yet. Windows support is **experimental**.

- **Module & Language Support (`partial`)**: CommonJS (`require`, `node_modules`, `exports`), ES Modules (`.mjs`, `"type": "module"`, `import.meta.url`, dynamic `import()`, top-level `await`), and TypeScript/JSX transpilation (`.ts`, `.tsx`, `.mts`, `.cts` via `oxc`).
- **Node.js & Native Addons (`partial` / `experimental`)**: Subset of `node:*` modules (`fs`, `path`, `events`, `buffer`, `http`, `https`, `tls`, `net`, `dgram`, `http2`, `dns`, `crypto`, `zlib`, `stream`, `url`, `child_process`, `worker_threads`, `cluster`, `async_hooks`/`AsyncLocalStorage`, `vm`, `readline`, `perf_hooks`) plus experimental N-API `.node` addon loading (`process.dlopen`).
- **Web / WinterTC & Built-in Tooling (`partial` / `experimental`)**: `fetch`, `WebSocket`, `AbortController`, `Headers`/`Request`/`Response`, `FormData`, `Blob`/`File`, WHATWG Streams, `crypto.subtle` (subset), `bun:sqlite`/`node:sqlite`, `kod test`, `kod build`, and `kod install` / `kod add`.
- **Concurrency (experimental)**: `SO_REUSEPORT` multi-worker clustering (`--workers [N|auto]`), cgroup v1/v2 memory detection (telemetry only), and HTTP/1 event-loop lag load shedding (HTTP 503).

### Module Status

Status legend: `stable` = backed by passing differential tests against Node.js; `partial` = works for common cases with known gaps; `experimental` = may be unsafe or incomplete; `stub` = not reliable. **No module is `stable` yet**, because the differential test harness does not exist yet.

| Area | Status | Known Gaps |
| :--- | :--- | :--- |
| JS / ESM / CJS / TS execution | `partial` | Error propagation, uncaught exceptions, and exit codes are incomplete; differential tests pending |
| `node:events`, `node:path` (POSIX) | `partial` | Listener exception handling; `path.win32` is a stub |
| `node:fs` | `partial` | Async methods wrap sync calls; missing several fd/stream APIs; Windows path handling |
| `node:buffer` | `partial` | Missing several typed read/write methods and encodings (`utf16le`, `base64url`) |
| `node:stream` | `partial` | Byte-based `highWaterMark` backpressure not yet enforced |
| `node:http` / `node:https` | `partial` | Hardening in progress (bounds, header validation, streaming bodies, real `remoteAddress`) |
| `node:http2` | `experimental` | Missing per-stream buffer bounds and full flow control |
| `node:crypto` / WebCrypto | `partial` | Missing `sign`/`verify` asymmetric keys, `generateKeyPair`, `scrypt`, `ECDH` |
| `node:child_process` | `partial` | `spawnSync` concurrency/bounds and Windows `.cmd`/`.bat` handling need fixes |
| `node:assert` | `stub` | `deepStrictEqual` currently uses `JSON.stringify` (unreliable for Map/Set/NaN/prototypes) |
| N-API (`process.dlopen`) | `experimental` | Subset of N-API; finalizers, refcounting, and ~65 N-API functions missing or incomplete |
| Package manager (`kod install` / `add`) | `experimental` | Integrity verification (`shasum`/`sha512`) and conflict resolution incomplete |
| Auto-tuner (`kod_tuner`) | `stub` | Currently telemetry-only (`--stats`); heap limit and adaptive pool resizing not yet applied |
| Windows support | `experimental` | Path handling, `.cmd` spawning, and socket options need hardening |

---

## License

Licensed under either of:
- Apache License, Version 2.0
- MIT License
at your option.
