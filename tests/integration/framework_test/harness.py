import os
import shutil
import socket
import subprocess
import time

TEST_DIR = os.path.dirname(os.path.abspath(__file__))
REPO_ROOT = os.path.abspath(os.path.join(TEST_DIR, "..", "..", ".."))


def find_kod_bin():
    env_bin = os.environ.get("KOD_BIN")
    if env_bin:
        return env_bin
    for rel in (
        os.path.join("target", "debug", "kod"),
        os.path.join("target", "release", "kod"),
    ):
        candidate = os.path.join(REPO_ROOT, rel)
        if os.path.isfile(candidate) and os.access(candidate, os.X_OK):
            return candidate
    found = shutil.which("kod")
    if found:
        return found
    raise FileNotFoundError("Could not locate 'kod' binary (set KOD_BIN or build workspace first)")


def pick_free_port():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_for_port(host, port, proc, timeout=10.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            out, err = proc.communicate()
            raise RuntimeError(f"Server exited early with code {proc.returncode}\nSTDOUT:\n{out}\nSTDERR:\n{err}")
        try:
            with socket.create_connection((host, port), timeout=0.25):
                return
        except OSError:
            time.sleep(0.05)
    raise TimeoutError(f"Timed out waiting for {host}:{port} after {timeout}s")


def start_framework_server(entry_file):
    port = pick_free_port()
    env = os.environ.copy()
    env["PORT"] = str(port)
    proc = subprocess.Popen(
        [find_kod_bin(), entry_file],
        cwd=TEST_DIR,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    wait_for_port("127.0.0.1", port, proc)
    return proc, port
