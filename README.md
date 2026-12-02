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
  - cgroup v1/v2 memory detection applied to SpiderMonkey GC heap limit (`JSGC_MAX_BYTES`) and reported via `--stats`.
  - Per-runtime event-loop scheduling delay measurement and HTTP/1 load shedding (with hysteresis).
  - Container/CPU-aware startup Tokio worker sizing (`kod_tuner`).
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
- **Concurrency (experimental)**: `SO_REUSEPORT` multi-worker clustering (`--workers [N|auto]`), cgroup v1/v2 memory limit enforcement (`JSGC_MAX_BYTES`), CPU/cgroup-aware Tokio worker sizing, and HTTP/1 event-loop scheduling-lag load shedding (HTTP 503 with hysteresis).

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
| N-API (`process.dlopen`) | `partial` | Core N-API v8 surface (90 functions) hardened with GC finalizers, weak refs, out-of-line views, per-TSFN queues, and bounded async pool; 56 Node v24 functions not yet implemented (see [Node-API Coverage](#node-api-n-api-coverage)) |
| Package manager (`kod install` / `add`) | `experimental` | Integrity verification (`shasum`/`sha512`) and conflict resolution incomplete |
| Auto-tuner (`kod_tuner`) | `experimental` | cgroup/config heap limit (`JSGC_MAX_BYTES`), CPU/cgroup Tokio worker sizing, scheduling-delay telemetry (`--stats`), and load shedding with hysteresis |
| Windows support | `experimental` | Path handling, `.cmd` spawning, and socket options need hardening |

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
