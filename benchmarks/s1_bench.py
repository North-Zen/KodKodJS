#!/usr/bin/env python3
"""
S1 Benchmark Runner: KodKodJS vs Node.js
Scenario: HTTP POST JSON + File Read + SHA-256 Hashing under load
"""

import concurrent.futures
import http.client
import json
import os
import subprocess
import time
import statistics

def get_peak_rss(pid):
    total = 0.0
    pids = [pid]
    try:
        with open(f"/proc/{pid}/task/{pid}/children") as f:
            pids += [int(p) for p in f.read().split()]
    except Exception:
        pass

    for p in pids:
        try:
            with open(f"/proc/{p}/status") as f:
                for line in f:
                    if line.startswith("VmHWM:"):
                        total += int(line.split()[1]) / 1024.0 # in MB
        except Exception:
            pass
    return total

def send_request(port):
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
        return (t1 - t0) * 1000.0 # ms
    except Exception as e:
        conn.close()
        return None

def benchmark_runtime(name, cmd, port, total_requests=1000, concurrency=25):
    print(f"\n[{name}] Starting server on port {port}...")
    env = os.environ.copy()
    env["PORT"] = str(port)
    
    proc = subprocess.Popen(cmd, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    
    # Wait for server to be ready
    ready = False
    for _ in range(50):
        time.sleep(0.1)
        lat = send_request(port)
        if lat is not None:
            ready = True
            break
            
    if not ready:
        print(f"[{name}] Server failed to start!")
        proc.kill()
        return None

    print(f"[{name}] Warming up with 50 requests...")
    for _ in range(50):
        send_request(port)

    print(f"[{name}] Benchmarking {total_requests} requests (concurrency: {concurrency})...")
    latencies = []
    t_start = time.perf_counter()
    
    with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as executor:
        futures = [executor.submit(send_request, port) for _ in range(total_requests)]
        for f in concurrent.futures.as_completed(futures):
            res = f.result()
            if res is not None:
                latencies.append(res)

    t_total = time.perf_counter() - t_start
    rss = get_peak_rss(proc.pid)
    
    proc.terminate()
    try:
        proc.wait(timeout=2)
    except Exception:
        proc.kill()

    if not latencies:
        return None

    latencies.sort()
    n = len(latencies)
    throughput = n / t_total

    return {
        "name": name,
        "completed": n,
        "throughput": throughput,
        "mean": statistics.mean(latencies),
        "p50": latencies[int(n * 0.50)],
        "p95": latencies[int(n * 0.95)],
        "p99": latencies[int(n * 0.99)],
        "rss": rss
    }

def main():
    print("=" * 70)
    print("  KodKodJS vs Node.js Scenario S1 Benchmark")
    print("  (HTTP POST JSON + File Read + SHA-256 Hashing)")
    print("=" * 70)

    app_path = os.path.abspath(os.path.join(os.path.dirname(__file__), "s1_app.js"))
    kod_bin = os.path.abspath(os.path.join(os.path.dirname(__file__), "../target/release/kod"))

    # Benchmark Node.js
    node_res = benchmark_runtime("Node.js", ["node", app_path], port=5001, total_requests=1000, concurrency=25)

    # Benchmark KodKodJS (Single worker)
    kod_res = benchmark_runtime("KodKod (1w)", [kod_bin, app_path], port=5002, total_requests=1000, concurrency=25)

    # Benchmark KodKodJS (4 Workers Cluster)
    kod_4w_res = benchmark_runtime("KodKod (4w)", [kod_bin, "--workers", "4", app_path], port=5003, total_requests=1000, concurrency=25)

    print("\n" + "=" * 80)
    print("  SCENARIO S1 RESULTS")
    print("=" * 80)
    print(f"{'Runtime':<12} | {'Req/sec':<10} | {'Mean (ms)':<10} | {'p50 (ms)':<10} | {'p95 (ms)':<10} | {'p99 (ms)':<10} | {'RSS (MB)':<10}")
    print("-" * 80)
    
    for r in [node_res, kod_res, kod_4w_res]:
        if r:
            print(f"{r['name']:<12} | {r['throughput']:<10.1f} | {r['mean']:<10.2f} | {r['p50']:<10.2f} | {r['p95']:<10.2f} | {r['p99']:<10.2f} | {r['rss']:<10.1f}")
    print("=" * 80)

if __name__ == "__main__":
    main()
