#!/usr/bin/env python3
"""Scenario S2: fixed-rate HTTP load against a server inside a memory-limited container.

Reports latency percentiles (with coordinated-omission correction), error counts, and the
peak/anonymous memory of the server's cgroup (Linux cgroup v2), plus whether the kernel
OOM-killed it. Needs `podman` (or a docker-compatible CLI via --engine) and these prepared inputs:

  * a volume with a Linux `kod` build:     --kod-volume (default kod-target, binary /target/release/kod)
  * a volume with the `oha` load generator: --oha-volume (default oha-bin, binary /oha/bin/oha)
  * an image with libstdc++ to run `kod`:   --kod-image (default kod-build:bookworm)

See benchmarks/README.md ("Scenario S2") for how to prepare them and for the measured results.
"""
import argparse
import json
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent


def sh(engine, *args, check=True, timeout=600):
    p = subprocess.run([engine, *args], capture_output=True, text=True, timeout=timeout)
    if check and p.returncode != 0:
        raise RuntimeError(f"{engine} {' '.join(args)}\n{p.stdout}\n{p.stderr}")
    return p.stdout.strip()


def cgroup_value(engine, name, path):
    out = sh(engine, "exec", name, "cat", path, check=False)
    return out


def stat_field(text, key):
    for line in text.splitlines():
        k, _, v = line.partition(" ")
        if k == key:
            return int(v)
    return 0


def run_runtime(args, runtime):  # `runtime` may carry an env suffix, see _measure
    pod = "s2-" + runtime.split(":")[0]
    sh(args.engine, "pod", "rm", "-f", pod, check=False)
    sh(args.engine, "pod", "create", "--name", pod)
    try:
        return _measure(args, runtime, pod)
    finally:
        sh(args.engine, "pod", "rm", "-f", pod, check=False)


def _measure(args, spec, pod):
    # spec is "kod", "node", or "kod:KEY=VAL,KEY2=VAL2" (environment for the server).
    runtime, _, env_spec = spec.partition(":")
    env_args = [a for kv in env_spec.split(",") if kv for a in ("-e", kv)]
    e = args.engine
    srv = f"s2-{runtime}-srv"
    mem = args.memory
    common = ["--pod", pod, "--memory", mem, "--memory-swap", mem, "--cpus", str(args.cpus), "-v", f"{HERE}:/b:ro"]
    if runtime == "kod":
        cmd = ["run", "-d", "--name", srv, *common, *env_args, "-v", f"{args.kod_volume}:/target:ro", args.kod_image,
               "/target/release/kod", "/b/s2_app.js"]
    else:
        cmd = ["run", "-d", "--name", srv, *common, *env_args, args.node_image, "node", "/b/s2_app.js"]
    sh(e, *cmd)
    oha = ["run", "--rm", "--pod", pod, "-v", f"{args.oha_volume}:/oha:ro", args.kod_image, "/oha/bin/oha"]
    url = "http://127.0.0.1:3000/"
    for _ in range(60):  # wait for the server to accept connections
        probe = subprocess.run([e, *oha, "-n", "1", "--no-tui", url], capture_output=True, text=True)
        if probe.returncode == 0:
            break
        time.sleep(0.5)
    else:
        raise RuntimeError(f"{runtime}: server did not start\n" + sh(e, "logs", srv, check=False))
    idle = int(cgroup_value(e, srv, "/sys/fs/cgroup/memory.current") or 0)
    sh(e, *oha, "-z", f"{args.warmup}s", "-q", str(args.rate), "--no-tui", url, check=False,
       timeout=args.warmup + 60)
    out = sh(e, *oha, "-z", f"{args.duration}s", "-q", str(args.rate), "--latency-correction",
             "--no-tui", "--output-format", "json", url, timeout=args.duration + 120)
    data = json.loads(out)
    peak = int(cgroup_value(e, srv, "/sys/fs/cgroup/memory.peak") or 0)
    current = int(cgroup_value(e, srv, "/sys/fs/cgroup/memory.current") or 0)
    stat = cgroup_value(e, srv, "/sys/fs/cgroup/memory.stat")
    events = cgroup_value(e, srv, "/sys/fs/cgroup/memory.events")
    oom_killed = sh(e, "inspect", srv, "--format", "{{.State.OOMKilled}}", check=False)
    mib = lambda b: b / 1048576
    pct = data.get("latencyPercentiles", {})
    summary = data.get("summary", {})
    return {
        "runtime": spec,
        "idle_MiB": round(mib(idle), 1),
        "peak_MiB": round(mib(peak), 1),
        "end_MiB": round(mib(current), 1),
        "anon_MiB": round(mib(stat_field(stat, "anon")), 1),
        "file_MiB": round(mib(stat_field(stat, "file")), 1),
        "oom_kill_events": stat_field(events, "oom_kill"),
        "oom_killed": oom_killed,
        "req_per_s": round(summary.get("requestsPerSec", 0)),
        "success_rate": summary.get("successRate"),
        "p50_ms": round(pct.get("p50", 0) * 1000, 2),
        "p99_ms": round(pct.get("p99", 0) * 1000, 2),
        "p99.9_ms": round(pct.get("p99.9", 0) * 1000, 2),
        "status": data.get("statusCodeDistribution"),
        "errors": data.get("errorDistribution"),
    }


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--engine", default="podman")
    ap.add_argument("--runtimes", default="kod+node",
                    help='"+"-separated specs, e.g. "kod+node" or "kod:KOD_GC_MALLOC_THRESHOLD_MB=38+kod" (env after ":", comma-separated)')
    ap.add_argument("--memory", default="128m")
    ap.add_argument("--cpus", type=float, default=2)
    ap.add_argument("--rate", type=int, default=2000)
    ap.add_argument("--duration", type=int, default=30)
    ap.add_argument("--warmup", type=int, default=5)
    ap.add_argument("--repeat", type=int, default=1)
    ap.add_argument("--kod-volume", default="kod-target")
    ap.add_argument("--oha-volume", default="oha-bin")
    ap.add_argument("--kod-image", default="kod-build:bookworm")
    ap.add_argument("--node-image", default="docker.io/library/node:24-slim")
    ap.add_argument("--json", action="store_true", help="print raw JSON results")
    args = ap.parse_args()
    results = []
    for rt in args.runtimes.split("+"):
        for _ in range(args.repeat):
            results.append(run_runtime(args, rt.strip()))
    if args.json:
        print(json.dumps(results, indent=2))
        return
    print(f"limit {args.memory}, {args.cpus} cpus, {args.rate} req/s for {args.duration}s (+{args.warmup}s warmup)")
    hdr = ["runtime", "idle_MiB", "peak_MiB", "anon_MiB", "req_per_s", "success_rate", "p50_ms", "p99_ms", "p99.9_ms", "oom_kill_events"]
    print(" | ".join(hdr))
    for r in results:
        print(" | ".join(str(r[h]) for h in hdr))
        if r["errors"]:
            print("   errors:", r["errors"])


if __name__ == "__main__":
    sys.exit(main())
