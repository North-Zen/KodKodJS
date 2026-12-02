#!/usr/bin/env python3
"""
KodKodJS vs Node.js Startup Latency & Per-Process Peak RSS Benchmark.

Measures cold process startup wall-clock latency and per-process peak RSS
using os.wait4(pid, 0) (never cumulative RUSAGE_CHILDREN.ru_maxrss).
"""

import math
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

RUNS = 50
WARMUP = 3
KOD_BIN = os.path.abspath(
    os.path.join(os.path.dirname(__file__), "../target/release/kod")
)
NODE_BIN = shutil.which("node")


def rusage_maxrss_to_mib(raw_maxrss: int) -> float:
    # Darwin reports ru_maxrss in bytes; Linux reports KiB.
    if sys.platform == "darwin":
        return raw_maxrss / (1024.0 * 1024.0)
    return raw_maxrss / 1024.0


def run_single(cmd):
    t0 = time.perf_counter()
    proc = subprocess.Popen(
        cmd,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    _, status, rusage = os.wait4(proc.pid, 0)
    t1 = time.perf_counter()
    exit_code = os.waitstatus_to_exitcode(status)
    if exit_code != 0:
        raise RuntimeError(f"Command {cmd} failed with exit code {exit_code}")
    return (t1 - t0) * 1000.0, rusage_maxrss_to_mib(rusage.ru_maxrss)


def summarize(values):
    ordered = sorted(values)
    n = len(ordered)
    mean_val = statistics.mean(ordered)
    std_val = statistics.stdev(ordered) if n > 1 else 0.0
    ci95 = 1.96 * std_val / math.sqrt(n) if n > 1 else 0.0
    return {
        "n": n,
        "mean": mean_val,
        "std": std_val,
        "ci95": ci95,
        "min": ordered[0],
        "max": ordered[-1],
        "p50": statistics.median(ordered),
        "p95": ordered[min(n - 1, int(n * 0.95))],
        "p99": ordered[min(n - 1, int(n * 0.99))],
    }


def measure_runs(cmd, runs=RUNS, warmup=WARMUP):
    for _ in range(warmup):
        run_single(cmd)

    durations = []
    rss_list = []
    for _ in range(runs):
        dur_ms, rss_mib = run_single(cmd)
        durations.append(dur_ms)
        rss_list.append(rss_mib)

    return {
        "latency": summarize(durations),
        "rss": summarize(rss_list),
    }


def get_system_info():
    node_ver = subprocess.check_output([NODE_BIN, "-v"], text=True).strip()
    kod_ver = subprocess.check_output([KOD_BIN, "--version"], text=True).strip()
    cpu_model = platform.processor() or "unknown"
    if sys.platform == "darwin":
        try:
            cpu_model = subprocess.check_output(
                ["sysctl", "-n", "machdep.cpu.brand_string"], text=True
            ).strip()
        except Exception:
            pass
    return {
        "os": f"{platform.system()} {platform.release()} ({platform.machine()})",
        "cpu": f"{cpu_model} ({os.cpu_count()} logical CPUs)",
        "node": node_ver,
        "kod": kod_ver,
    }


def main():
    if not NODE_BIN:
        raise SystemExit("node binary not found in PATH")
    if not os.path.exists(KOD_BIN):
        raise SystemExit(f"release binary not found at {KOD_BIN}; run `cargo build --release`")

    info = get_system_info()
    print("=" * 96)
    print(f"  KodKodJS vs Node.js Cold Startup & Per-Process Peak RSS ({RUNS} measured runs, {WARMUP} warmup)")
    print(f"  OS: {info['os']} | CPU: {info['cpu']}")
    print(f"  Runtimes: {info['kod']} | Node {info['node']} | Build: cargo build --release")
    print("=" * 96)

    with tempfile.NamedTemporaryFile("w", suffix=".js", delete=False) as empty_file:
        empty_file.write("")
        empty_path = empty_file.name

    with tempfile.NamedTemporaryFile("w", suffix=".js", delete=False) as hello_file:
        hello_file.write("console.log('hello');")
        hello_path = hello_file.name

    try:
        scenarios = [
            ("Node.js (empty)", [NODE_BIN, empty_path]),
            ("KodKodJS (empty)", [KOD_BIN, empty_path]),
            ("Node.js (hello.js)", [NODE_BIN, hello_path]),
            ("KodKodJS (hello.js)", [KOD_BIN, hello_path]),
        ]

        results = []
        for idx, (label, cmd) in enumerate(scenarios, start=1):
            print(f"[{idx}/{len(scenarios)}] Benchmarking {label}...")
            results.append((label, measure_runs(cmd)))

        print("\n" + "=" * 116)
        header = (
            f"{'Runtime & Scenario':<22} | {'Mean +- 95% CI (ms)':<21} | {'Stdev':<7} | "
            f"{'p50':<7} | {'p95':<7} | {'p99':<7} | {'Min/Max (ms)':<15} | {'Peak RSS +- 95% CI (MiB)':<24}"
        )
        print(header)
        print("-" * len(header))

        for label, data in results:
            lat = data["latency"]
            rss = data["rss"]
            lat_ci = f"{lat['mean']:.2f} +- {lat['ci95']:.2f}"
            minmax = f"{lat['min']:.1f} / {lat['max']:.1f}"
            rss_ci = f"{rss['mean']:.2f} +- {rss['ci95']:.2f}"
            print(
                f"{label:<22} | {lat_ci:<21} | {lat['std']:<7.2f} | "
                f"{lat['p50']:<7.2f} | {lat['p95']:<7.2f} | {lat['p99']:<7.2f} | {minmax:<15} | {rss_ci:<24}"
            )
    finally:
        os.remove(empty_path)
        os.remove(hello_path)


if __name__ == "__main__":
    main()
