<p align="center">
  <img src="assets/logo.png" alt="KodKodJS logo" width="560" />
</p>

<h1 align="center">KodKodJS</h1>

<p align="center">
  A memory-lean JavaScript and TypeScript runtime, written in Rust on Mozilla's SpiderMonkey engine.
</p>

<p align="center">
  <a href="https://github.com/archmage-io/KodKodJS/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/archmage-io/KodKodJS/actions/workflows/ci.yml/badge.svg" /></a>
  <img alt="Status: experimental, pre-1.0" src="https://img.shields.io/badge/status-experimental%20pre--1.0-orange" />
  <img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" />
</p>

---

## Overview

KodKodJS (`kod`) is a runtime for JavaScript and TypeScript services, designed around one priority: **a small, predictable memory footprint**, so that many services can share a host or run in tightly limited containers.

- **Lean by design:** memory footprint is the primary design target. See [benchmarks/README.md](benchmarks/README.md) for reproducible startup, S1, S2 container, and HTTP keep-alive measurements.
- **Memory-safe host:** networking, TLS (`rustls`), and cryptography (RustCrypto) build on Rust implementations; `unsafe` code is concentrated at the engine and native-addon boundary.
- **Independent engine:** runs on SpiderMonkey, a mature, standards-focused engine that rarely appears in server-side runtimes.
- **Container-aware:** reads cgroup v1/v2 limits and can shed load with HTTP 503 when the event loop falls behind. The detected memory limit is applied to the JavaScript GC heap.
- **Batteries included:** TypeScript/JSX, bundler, package manager, test runner, SQLite, `fetch`, and WebSocket are built in.
- **Secure by default:** TLS verification is on, request sizes and headers are bounded, and package tarballs are integrity-checked and extracted safely.

> **Status: experimental, pre-1.0.** KodKodJS implements a partial subset of the `node:*` built-in APIs and an experimental subset of Node-API. It is not a drop-in replacement for any existing runtime. See [Module Status](#module-status) for exactly what works today. Nothing on this page is claimed without a note on how well it is verified.

---

## Quick Start

```bash
# Build (see "Building from Source" for prerequisites)
cargo build --release

# Run a script
./target/release/kod examples/hello.js

# Run TypeScript directly
./target/release/kod app.ts

# A minimal HTTP service
cat > server.ts <<'EOF'
import http from "node:http";

http.createServer((_req, res) => {
  res.setHeader("content-type", "text/plain");
  res.end("hello from kod\n");
}).listen(3000);
EOF
./target/release/kod server.ts
```

---

## Features

- **Language:** CommonJS, ES Modules (`import.meta`, dynamic `import()`, top-level `await`), and TypeScript/JSX transpilation via `oxc`.
- **Networking:** HTTP/1.1, HTTP/2 (experimental), TLS, WebSocket, TCP, UDP, and DNS.
- **Web APIs:** `fetch`, `Headers`/`Request`/`Response`, `AbortController`, `FormData`, `Blob`/`File`, WHATWG Streams, and a `crypto.subtle` subset.
- **Built-in tooling:** `kod test`, `kod build` (bundler), `kod install` / `kod add` (package manager), and embedded SQLite.
- **Concurrency:** multi-worker clustering with `SO_REUSEPORT` (`--workers [N|auto]`), `worker_threads`, and event-loop-lag load shedding.
- **Tuning:** `--workers [N|auto]` sets the number of worker processes (default: one), `--tune on|off` toggles the self-tuning controller (default `on`), and `--stats` prints live tuning metrics. With tuning on, the detected cgroup memory limit (minus headroom) is applied to the GC heap, garbage collection is triggered earlier by malloc-backed memory (`KOD_GC_MALLOC_THRESHOLD_MB` overrides the 4 MiB default), Tokio worker threads are sized from the available CPUs or cgroup quota, and HTTP/1 requests are shed with a 503 when event-loop scheduling delay stays high. Pool sizes are chosen at startup, not resized at runtime.
- **Native extensions:** Node-API (`.node`) addon loading through `process.dlopen`.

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
│   └── kod_tuner/          # Concurrency tuner (cgroup heap/CPU sizing, lag telemetry, load shedder)
├── js/                     # Core JavaScript built-ins (`node:path`, `node:events`, `node:url`, etc.)
├── examples/               # Standalone runtime demo scripts
├── tests/                  # Differential Node parity tests, integration suites & N-API fixtures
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
git clone git@github.com:archmage-io/KodKodJS.git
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

> **Status notice:** KodKodJS is **pre-1.0 (`v0.2.x`)**. Core HTTP/runtime modules verified against Node.js in `tests/compat/` are marked `stable`; do not assume drop-in parity for modules still marked `partial` or `experimental`. Windows support is **experimental**.

- **Module & Language Support (`stable` core / `partial` edge cases)**: CommonJS (`require`, `node_modules`, `exports`), ES Modules (`.mjs`, `"type": "module"`, `import.meta.url`, dynamic `import()`, top-level `await`), TypeScript/JSX transpilation (`.ts`, `.tsx`, `.mts`, `.cts` via `oxc`), and process lifecycle (`process.on('SIGINT'/'SIGTERM')`, `process.kill()`, clean `process.exit()`).
- **Node.js & Native Addons**: Tested `node:*` built-ins (`events`, `path`, `fs`, `buffer`, `http`, `net`, `dns`, `zlib`, `stream`, `url`, `assert`, `child_process`, `worker_threads`, timers) plus partial/experimental modules (`https`, `tls`, `http2`, `dgram`, `crypto`, `sqlite`, `cluster`, `async_hooks`/`AsyncLocalStorage`, `vm`, `readline`, `perf_hooks`) and N-API `.node` addon loading (`process.dlopen`).
- **Web / WinterTC & Built-in Tooling**: `fetch`, `AbortController`, `Headers`/`Request`/`Response`, `FormData`, `Blob`/`File`, WHATWG Streams, `WebSocket`, `crypto.subtle` (subset), `bun:sqlite`/`node:sqlite`, `kod test`, `kod build`, and `kod install` / `kod add`.
- **Concurrency (`experimental`)**: `SO_REUSEPORT` multi-worker clustering (`--workers [N|auto]`) with concurrent crash fail-fast & graceful `SIGTERM` forwarding, cgroup v1/v2 memory limit enforcement (`JSGC_MAX_BYTES`), CPU/cgroup-aware Tokio worker sizing, and HTTP/1 event-loop scheduling-lag load shedding (HTTP 503 with hysteresis).

### Module Status

Status legend: `stable` = backed by passing differential tests against Node.js (`tests/compat/`); `partial` = works for common cases with known gaps or unit/integration tests only; `experimental` = may be incomplete on edge cases; `stub` = not reliable.

| Area | Status | Verification & Known Gaps |
| :--- | :--- | :--- |
| JS / CJS / TS / CLI lifecycle | `stable` | Verified in `tests/compat/loader/`, `tests/compat/process/signals.js`, and `cli_exit_codes.rs`; complex ESM cycle edge cases ongoing |
| `node:events`, `node:path`, `node:url`, `node:assert`, `stdio` | `stable` | Backed by `tests/compat/` (`events`, `path/basic`, `path/win32`, `url`, `assert`, `stdio`) |
| `node:fs` / `node:fs/promises` | `stable` | Backed by `tests/compat/fs/basic.js` (POSIX ops, async threadpool, binary streams); Windows path edge cases `experimental` |
| `node:buffer`, `node:stream`, `node:zlib` | `stable` | Backed by `tests/compat/buffer/`, `tests/compat/stream/`, `tests/compat/zlib/` |
| Timers (`setTimeout`/`setInterval`/`setImmediate`/`.unref()`) | `stable` | Backed by `tests/compat/timers/basic.js` and `timers/promises` |
| `node:http` & `fetch` / `AbortController` | `stable` | Backed by `tests/compat/http/` (`basic`, `close_drain`, `keepalive`) and `tests/compat/fetch/basic.js`; streaming `fetch` response bodies still `partial` |
| `node:net` & `node:dns` | `stable` | Backed by `tests/compat/net/basic.js`; half-open socket (`allowHalfOpen`) & DNS SRV/TXT still `partial` |
| `node:child_process`, `worker_threads` | `stable` | Backed by `tests/compat/child_process/basic.js` and `tests/compat/misc/task_6_10.js`; Windows `.cmd`/`.bat` needs native Windows verification |
| `node:crypto` / WebCrypto | `partial` | `tests/compat/crypto/hash_hmac.js` passes; missing `sign`/`verify` asymmetric keys, `generateKeyPair`, `scrypt`, `ECDH` |
| `node:https` / `node:tls` | `partial` | Tested in `integration_scripts` & Rust unit tests; differential `tests/compat/` pending |
| `node:http2`, `node:sqlite`, `vm`, `cluster`, `perf_hooks`, `readline` | `experimental` | Tested by Rust unit & `tests/integration/` suites, not yet in differential `tests/compat/` |
| N-API (`process.dlopen`) | `partial` | Core N-API v8 C surface (`tests/napi/test_napi.js`) hardened & passing; real `napi-rs` addon test & 56 remaining Node v24 functions pending |
| Package manager (`kod install` / `add`) | `experimental` | Sha512/shasum integrity verified in Rust unit tests; registry/lockfile edge cases ongoing |
| Auto-tuner (`kod_tuner`) | `experimental` | cgroup/config heap limit (`JSGC_MAX_BYTES`), 4 MiB GC malloc threshold, CPU/cgroup Tokio sizing, lag shedding with hysteresis |
| Windows support | `experimental` | Release binary builds & Win32 path/socket guards present; full native Windows CI/compat run pending |

### Node-API (N-API) Coverage

`napi_get_version` reports **N-API version 8**. Native C/C++ addons compiled against official `<node_api.h>` (C-ABI only; V8 C++ headers / `nan` are not supported) can be loaded via `process.dlopen` / `require('./addon.node')`.

**Implemented (90 functions):**
- **Module & Version:** `napi_module_register`, `napi_get_version`
- **Scopes & References:** `napi_open_handle_scope`, `napi_close_handle_scope`, `napi_open_escapable_handle_scope`, `napi_close_escapable_handle_scope`, `napi_escape_handle`, `napi_create_reference`, `napi_delete_reference`, `napi_reference_ref`, `napi_reference_unref`, `napi_get_reference_value`
- **Primitives & Value Creation:** `napi_get_undefined`, `napi_get_null`, `napi_get_boolean`, `napi_get_global`, `napi_create_int32`, `napi_create_uint32`, `napi_create_int64`, `napi_create_double`, `napi_create_string_utf8`, `napi_create_object`, `napi_create_array`, `napi_create_array_with_length`, `napi_create_function`, `napi_create_error`, `napi_create_type_error`
- **Value Inspection & Coercion:** `napi_typeof`, `napi_get_value_int32`, `napi_get_value_uint32`, `napi_get_value_int64`, `napi_get_value_double`, `napi_get_value_bool`, `napi_get_value_string_utf8`, `napi_coerce_to_bool`, `napi_coerce_to_number`, `napi_coerce_to_object`, `napi_coerce_to_string`, `napi_strict_equals`, `napi_instanceof`, `napi_is_array`
- **Properties & Elements:** `napi_define_properties`, `napi_set_named_property`, `napi_get_named_property`, `napi_has_named_property`, `napi_set_property`, `napi_get_property`, `napi_has_property`, `napi_delete_property`, `napi_get_property_names`, `napi_set_element`, `napi_get_element`, `napi_get_array_length`
- **Functions, Classes & Object Wrap:** `napi_get_cb_info`, `napi_call_function`, `napi_new_instance`, `napi_get_new_target`, `napi_define_class`, `napi_wrap`, `napi_unwrap`, `napi_remove_wrap`
- **Errors & Exceptions:** `napi_throw`, `napi_throw_error`, `napi_throw_type_error`, `napi_is_exception_pending`, `napi_get_and_clear_last_exception`, `napi_get_last_error_info`
- **Buffers, ArrayBuffers & TypedArrays:** `napi_is_buffer`, `napi_create_buffer`, `napi_create_buffer_copy`, `napi_get_buffer_info`, `napi_is_arraybuffer`, `napi_create_arraybuffer`, `napi_get_arraybuffer_info`, `napi_is_typedarray`, `napi_create_typedarray`, `napi_get_typedarray_info`
- **Promises, Async Work & Threadsafe Functions:** `napi_create_promise`, `napi_resolve_deferred`, `napi_reject_deferred`, `napi_create_async_work`, `napi_delete_async_work`, `napi_queue_async_work`, `napi_cancel_async_work`, `napi_create_threadsafe_function`, `napi_call_threadsafe_function`, `napi_release_threadsafe_function`, `napi_acquire_threadsafe_function`, `napi_ref_threadsafe_function`, `napi_unref_threadsafe_function`

**Not Yet Implemented (56 Node v24 N-API functions):**
- **Strings:** `napi_create_string_latin1`, `napi_create_string_utf16`, `napi_get_value_string_latin1`, `napi_get_value_string_utf16`
- **BigInt & Date:** `napi_create_bigint_int64`, `napi_create_bigint_uint64`, `napi_create_bigint_words`, `napi_get_value_bigint_int64`, `napi_get_value_bigint_uint64`, `napi_get_value_bigint_words`, `napi_create_date`, `napi_get_date_value`, `napi_is_date`
- **External / DataView / ArrayBuffer Controls:** `napi_create_external`, `napi_get_value_external`, `napi_create_external_buffer`, `napi_create_external_arraybuffer`, `napi_create_dataview`, `napi_get_dataview_info`, `napi_is_dataview`, `napi_detach_arraybuffer`, `napi_is_detached_arraybuffer`, `napi_adjust_external_memory`
- **Symbols, Prototypes, Type Tags, Freeze/Seal & Properties:** `napi_create_symbol`, `napi_get_prototype`, `napi_create_object_with_properties`, `napi_get_all_property_names`, `napi_has_own_property`, `napi_has_element`, `napi_delete_element`, `napi_type_tag_object`, `napi_check_object_type_tag`, `napi_object_freeze`, `napi_object_seal`, `napi_add_finalizer`
- **Errors & Status:** `napi_create_range_error`, `napi_throw_range_error`, `napi_is_error`, `napi_is_promise`, `napi_fatal_error`, `napi_fatal_exception`
- **Environment, Async Contexts & Event Loop Hooks:** `napi_get_node_version`, `napi_get_uv_event_loop`, `napi_set_instance_data`, `napi_get_instance_data`, `napi_add_env_cleanup_hook`, `napi_remove_env_cleanup_hook`, `napi_add_async_cleanup_hook`, `napi_remove_async_cleanup_hook`, `napi_async_init`, `napi_async_destroy`, `napi_make_callback`, `napi_open_callback_scope`, `napi_close_callback_scope`, `napi_get_threadsafe_function_context`, `napi_run_script`

---

## License

Licensed under either of:
- Apache License, Version 2.0
- MIT License
at your option.
