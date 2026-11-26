#!/usr/bin/env python3
"""
KodKodJS vs Node.js Startup and Memory Benchmark
Evaluates startup time and peak RSS memory across multiple runs.
"""

import os
import subprocess
import time
import statistics
import tempfile
import resource

RUNS = 50
KOD_BIN = os.path.abspath(os.path.join(os.path.dirname(__file__), "../target/release/kod"))
NODE_BIN = "/home/msone-dev/.local/bin/node"

def measure_runs(cmd, runs=RUNS):
    durations = []
    max_rss_list = []

    for _ in range(runs):
        rusage_start = resource.getrusage(resource.RUSAGE_CHILDREN)
        t0 = time.perf_counter()
        proc = subprocess.run(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True
        )
        t1 = time.perf_counter()
        rusage_end = resource.getrusage(resource.RUSAGE_CHILDREN)

        durations.append((t1 - t0) * 1000.0) # in ms
        # ru_maxrss on Linux is in kilobytes
        max_rss_list.append(rusage_end.ru_maxrss / 1024.0) # in MB

    durations.sort()
    p50 = statistics.median(durations)
    p95 = durations[int(runs * 0.95)]
    p99 = durations[int(runs * 0.99)]
    mean_val = statistics.mean(durations)
    std_val = statistics.stdev(durations) if len(durations) > 1 else 0.0
    mean_rss = statistics.mean(max_rss_list) if max_rss_list else 0.0

    return {
        "mean": mean_val,
        "std": std_val,
        "min": durations[0],
        "max": durations[-1],
        "p50": p50,
        "p95": p95,
        "p99": p99,
        "rss_mb": mean_rss
    }

def main():
    print("=" * 60)
    print(f"  KodKodJS vs Node.js Startup Benchmark ({RUNS} iterations)")
    print("=" * 60)

    with tempfile.NamedTemporaryFile("w", suffix=".js", delete=False) as empty_file:
        empty_file.write("")
        empty_path = empty_file.name

    with tempfile.NamedTemporaryFile("w", suffix=".js", delete=False) as hello_file:
        hello_file.write("console.log('hello');")
        hello_path = hello_file.name

    try:
        print("\n[1/4] Benchmarking Node.js (empty script)...")
        node_empty = measure_runs([NODE_BIN, empty_path])

        print("[2/4] Benchmarking KodKodJS (empty script)...")
        kod_empty = measure_runs([KOD_BIN, empty_path])

        print("[3/4] Benchmarking Node.js (console.log hello)...")
        node_hello = measure_runs([NODE_BIN, hello_path])

        print("[4/4] Benchmarking KodKodJS (console.log hello)...")
        kod_hello = measure_runs([KOD_BIN, hello_path])

        print("\n" + "=" * 80)
        print("  SUMMARY RESULTS")
        print("=" * 80)
        header = f"{'Runtime & Scenario':<26} | {'Mean (ms)':<10} | {'p50 (ms)':<9} | {'p95 (ms)':<9} | {'p99 (ms)':<9} | {'Peak RSS (MB)':<12}"
        print(header)
        print("-" * len(header))

        rows = [
            ("Node.js (empty)", node_empty),
            ("KodKodJS (empty)", kod_empty),
            ("Node.js (hello.js)", node_hello),
            ("KodKodJS (hello.js)", kod_hello),
        ]

        for label, data in rows:
            print(f"{label:<26} | {data['mean']:<10.2f} | {data['p50']:<9.2f} | {data['p95']:<9.2f} | {data['p99']:<9.2f} | {data['rss_mb']:<12.2f}")

    finally:
        os.remove(empty_path)
        os.remove(hello_path)

if __name__ == "__main__":
    main()
