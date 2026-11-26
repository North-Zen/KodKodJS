<p align="center">
  <img width="666" height="208" alt="image" src="https://github.com/user-attachments/assets/6ad58da1-91ba-44cb-b37c-d1af02c85a80" />
</p>

# KodKodJS

KodKodJS is a JavaScript runtime built in Rust using Mozilla's SpiderMonkey (Firefox) engine, targeting Node.js compatibility with adaptive concurrency management.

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

## Research & Design Specifications

Comprehensive research documentation, design rationales, hypothesis falsification plans (H1–H6), and evaluation criteria are maintained in the **ARCHMAGE** knowledge repository (`codedhims/Atelier/RND/KodKodJS/README.md`).

---

## License

Licensed under either of:
- Apache License, Version 2.0
- MIT License
at your option.
