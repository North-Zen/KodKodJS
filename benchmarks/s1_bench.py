#!/usr/bin/env python3
"""
S1 Benchmark Runner: KodKodJS vs Node.js
Scenario: HTTP POST JSON + File Read + SHA-256 Hashing + crypto.randomUUID under load.

Measures throughput, latency percentiles, errors, and cross-platform per-process tree
Peak RSS across multiple trials with stdev and 95% confidence intervals.
"""

import concurrent.futures
import http.client
import json
import math
import os
import platform
import shutil
import socket
import statistics
import subprocess
import sys
import threading
import time

TRIALS = 5
REQUESTS_PER_TRIAL = 1000
CONCURRENCY = 25


def pick_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def list_descendant_pids(root_pid: int) -> list[int]:
    pids = [root_pid]
    seen = {root_pid}
    queue = [root_pid]
    while queue:
        parent = queue.pop(0)
        children = []
        if sys.platform.startswith("linux"):
            task_dir = f"/proc/{parent}/task"
            try:
                for tid in os.listdir(task_dir):
                    with open(os.path.join(task_dir, tid, "children")) as f:
                        children.extend(int(p) for p in f.read().split())
            except Exception:
                pass
        else:
            try:
                out = subprocess.check_output(
                    ["pgrep", "-P", str(parent)],
                    stderr=subprocess.DEVNULL,
                    text=True,
                )
                children.extend(int(line.strip()) for line in out.splitlines() if line.strip())
            except Exception:
                pass
        for child in children:
            if child not in seen:
                seen.add(child)
                pids.append(child)
                queue.append(child)
    return pids


def sample_tree_rss_mib(root_pid: int) -> float:
    pids = list_descendant_pids(root_pid)
    if sys.platform.startswith("linux"):
        total_kib = 0
        for p in pids:
            try:
                with open(f"/proc/{p}/status") as f:
                    for line in f:
                        if line.startswith("VmRSS:"):
                            total_kib += int(line.split()[1])
                            break
            except Exception:
                pass
        return total_kib / 1024.0

    try:
        pid_arg = ",".join(str(p) for p in pids)
        out = subprocess.check_output(
            ["ps", "-o", "rss=", "-p", pid_arg],
            stderr=subprocess.DEVNULL,
            text=True,
        )
        total_kib = sum(int(line.strip()) for line in out.splitlines() if line.strip())
        return total_kib / 1024.0
    except Exception:
        return 0.0


def sample_tree_hwm_mib(root_pid: int) -> float:
    if not sys.platform.startswith("linux"):
        return sample_tree_rss_mib(root_pid)
    total_kib = 0
    for p in list_descendant_pids(root_pid):
        try:
            with open(f"/proc/{p}/status") as f:
                for line in f:
                    if line.startswith("VmHWM:"):
                        total_kib += int(line.split()[1])
                        break
        except Exception:
            pass
    return total_kib / 1024.0


def send_request(port: int):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    payload = json.dumps({"username": "developer", "password": "secure_master_password"})
    headers = {"Content-Type": "application/json"}

    t0 = time.perf_counter()
    try:
        conn.request("POST", "/auth", body=payload, headers=headers)
        res = conn.getresponse()
        _ = res.read()
        t1 = time.perf_counter()
        conn.close()
        if res.status != 200:
            return None
        return (t1 - t0) * 1000.0
    except Exception:
        try:
            conn.close()
        except Exception:
            pass
        return None


def summarize(values):
    n = len(values)
    mean_val = statistics.mean(values)
    std_val = statistics.stdev(values) if n > 1 else 0.0
    ci95 = 1.96 * std_val / math.sqrt(n) if n > 1 else 0.0
    return {
        "mean": mean_val,
        "std": std_val,
        "ci95": ci95,
        "min": min(values),
        "max": max(values),
    }


def run_trial(cmd, total_requests=REQUESTS_PER_TRIAL, concurrency=CONCURRENCY):
    port = pick_free_port()
    env = os.environ.copy()
    env["PORT"] = str(port)

    proc = subprocess.Popen(
        cmd,
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        text=True,
    )

    ready = False
    for _ in range(60):
        time.sleep(0.05)
        if proc.poll() is not None:
            break
        if send_request(port) is not None:
            ready = True
            break

    if not ready:
        proc.kill()
        stderr = proc.stderr.read() if proc.stderr else ""
        raise RuntimeError(f"Server failed to start for {cmd}: {stderr.strip()}")

    for _ in range(50):
        send_request(port)

    peak_rss_mib = sample_tree_rss_mib(proc.pid)
    stop_sampler = threading.Event()

    def sampler():
        nonlocal peak_rss_mib
        while not stop_sampler.is_set():
            rss = max(sample_tree_rss_mib(proc.pid), sample_tree_hwm_mib(proc.pid))
            if rss > peak_rss_mib:
                peak_rss_mib = rss
            stop_sampler.wait(0.05)

    sampler_thread = threading.Thread(target=sampler, daemon=True)
    sampler_thread.start()

    latencies = []
    errors = 0
    t_start = time.perf_counter()
    with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as executor:
        futures = [executor.submit(send_request, port) for _ in range(total_requests)]
        for f in concurrent.futures.as_completed(futures):
            res = f.result()
            if res is None:
                errors += 1
            else:
                latencies.append(res)
    t_total = time.perf_counter() - t_start

    stop_sampler.set()
    sampler_thread.join(timeout=1.0)
    peak_rss_mib = max(
        peak_rss_mib,
        sample_tree_rss_mib(proc.pid),
        sample_tree_hwm_mib(proc.pid),
    )

    proc.terminate()
    try:
        proc.wait(timeout=3)
    except Exception:
        proc.kill()
        proc.wait(timeout=3)

    if not latencies:
        raise RuntimeError(f"All requests failed for {cmd}")

    latencies.sort()
    n = len(latencies)
    return {
        "completed": n,
        "errors": errors,
        "throughput": n / t_total,
        "mean_ms": statistics.mean(latencies),
        "p50_ms": statistics.median(latencies),
        "p95_ms": latencies[min(n - 1, int(n * 0.95))],
        "p99_ms": latencies[min(n - 1, int(n * 0.99))],
        "peak_rss_mib": peak_rss_mib,
    }


def benchmark_runtime(name, cmd, trials=TRIALS):
    print(f"\n[{name}] Running {trials} trials x {REQUESTS_PER_TRIAL} requests (concurrency={CONCURRENCY})...")
    trial_results = [run_trial(cmd) for _ in range(trials)]
    return {
        "name": name,
        "trials": trials,
        "throughput": summarize([t["throughput"] for t in trial_results]),
        "mean_ms": summarize([t["mean_ms"] for t in trial_results]),
        "p50_ms": summarize([t["p50_ms"] for t in trial_results]),
        "p95_ms": summarize([t["p95_ms"] for t in trial_results]),
        "p99_ms": summarize([t["p99_ms"] for t in trial_results]),
        "peak_rss_mib": summarize([t["peak_rss_mib"] for t in trial_results]),
        "total_errors": sum(t["errors"] for t in trial_results),
        "total_completed": sum(t["completed"] for t in trial_results),
    }


def main():
    node_bin = shutil.which("node")
    if not node_bin:
        raise SystemExit("node binary not found in PATH")
    kod_bin = os.path.abspath(os.path.join(os.path.dirname(__file__), "../target/release/kod"))
    if not os.path.exists(kod_bin):
        raise SystemExit(f"release binary not found at {kod_bin}; run `cargo build --release`")
    app_path = os.path.abspath(os.path.join(os.path.dirname(__file__), "s1_app.js"))

    node_ver = subprocess.check_output([node_bin, "-v"], text=True).strip()
    kod_ver = subprocess.check_output([kod_bin, "--version"], text=True).strip()

    print("=" * 96)
    print("  KodKodJS vs Node.js Scenario S1 Benchmark (HTTP POST JSON + fs.readFileSync + SHA-256 + UUID)")
    print(f"  OS: {platform.system()} {platform.release()} ({platform.machine()}) | CPUs: {os.cpu_count()}")
    print(f"  Runtimes: {kod_ver} | Node {node_ver} | {TRIALS} trials x {REQUESTS_PER_TRIAL} reqs (c={CONCURRENCY})")
    print("=" * 96)

    results = [
        benchmark_runtime("Node.js", [node_bin, app_path]),
        benchmark_runtime("KodKod (1w)", [kod_bin, app_path]),
        benchmark_runtime("KodKod (4w)", [kod_bin, "--workers", "4", app_path]),
    ]

    print("\n" + "=" * 124)
    header = (
        f"{'Runtime':<12} | {'Req/s (mean +- 95% CI)':<23} | {'p50 (ms)':<10} | "
        f"{'p95 (ms)':<10} | {'p99 (ms)':<10} | {'Peak RSS MiB (mean +- 95% CI)':<29} | {'Errors'}"
    )
    print(header)
    print("-" * len(header))

    for r in results:
        tp = r["throughput"]
        rss = r["peak_rss_mib"]
        tp_str = f"{tp['mean']:.1f} +- {tp['ci95']:.1f}"
        rss_str = f"{rss['mean']:.2f} +- {rss['ci95']:.2f}"
        print(
            f"{r['name']:<12} | {tp_str:<23} | {r['p50_ms']['mean']:<10.2f} | "
            f"{r['p95_ms']['mean']:<10.2f} | {r['p99_ms']['mean']:<10.2f} | {rss_str:<29} | "
            f"{r['total_errors']}/{r['total_completed'] + r['total_errors']}"
        )
    print("=" * 124)


if __name__ == "__main__":
    main()
