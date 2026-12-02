#!/usr/bin/env python3
"""Measure persistent HTTP/1.1 keep-alive throughput, tail latency, and VmHWM RSS on S2."""
import http.client
import os
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
APP = str(HERE / "s2_app.js")
KOD = str(ROOT / "target" / "release" / "kod")


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def read_vmhwm_mib(pid: int) -> float:
    if not sys.platform.startswith("linux"):
        return 0.0
    try:
        with open(f"/proc/{pid}/status") as f:
            for line in f:
                if line.startswith("VmHWM:"):
                    return int(line.split()[1]) / 1024.0
    except Exception:
        pass
    return 0.0


def run_bench(name: str, cmd: list[str], concurrency: int = 20, requests: int = 4000, warmup: int = 300):
    port = free_port()
    env = dict(os.environ, PORT=str(port))
    proc = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    try:
        for _ in range(100):
            try:
                c = http.client.HTTPConnection("127.0.0.1", port, timeout=2)
                c.request("GET", "/")
                r = c.getresponse()
                r.read()
                c.close()
                break
            except Exception:
                time.sleep(0.02)
        else:
            raise RuntimeError(f"{name} failed to start: {proc.stderr.read().decode()}")

        def worker(count: int, latencies: list[float], errors: list[int]):
            conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
            for _ in range(count):
                t0 = time.perf_counter()
                try:
                    conn.request("GET", "/")
                    resp = conn.getresponse()
                    body = resp.read()
                    if resp.status != 200 or not body:
                        errors[0] += 1
                    else:
                        latencies.append((time.perf_counter() - t0) * 1000.0)
                except Exception:
                    errors[0] += 1
                    try:
                        conn.close()
                    except Exception:
                        pass
                    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
            conn.close()

        worker(warmup, [], [0])

        threads = []
        per_t = requests // concurrency
        all_lats = [[] for _ in range(concurrency)]
        all_errs = [[0] for _ in range(concurrency)]
        t_start = time.perf_counter()
        for i in range(concurrency):
            t = threading.Thread(target=worker, args=(per_t, all_lats[i], all_errs[i]))
            t.start()
            threads.append(t)
        for t in threads:
            t.join()
        elapsed = time.perf_counter() - t_start

        merged = sorted(x for sub in all_lats for x in sub)
        total_err = sum(e[0] for e in all_errs)
        hwm = read_vmhwm_mib(proc.pid)
        rps = len(merged) / elapsed
        p50 = merged[int(len(merged) * 0.50)] if merged else 0.0
        p99 = merged[min(len(merged) - 1, int(len(merged) * 0.99))] if merged else 0.0
        p999 = merged[min(len(merged) - 1, int(len(merged) * 0.999))] if merged else 0.0
        print(
            f"{name:14s} | {rps:7.1f} req/s | p50={p50:5.2f}ms | p99={p99:5.2f}ms | "
            f"p99.9={p999:5.2f}ms | VmHWM={hwm:5.1f}MiB | err={total_err}"
        )
    finally:
        proc.terminate()
        proc.wait(timeout=5)


if __name__ == "__main__":
    for trial in range(3):
        print(f"--- Trial {trial + 1} ---")
        run_bench("Node.js", ["node", APP])
        run_bench("KodKod", [KOD, APP])
