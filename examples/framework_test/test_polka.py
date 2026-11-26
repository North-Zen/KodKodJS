import subprocess
import time
import urllib.request
import json
import sys
import os

PORT = 3013
env = os.environ.copy()
env['PORT'] = str(PORT)

print(f"Starting KodKodJS Polka server on port {PORT}...")
proc = subprocess.Popen(
    ["../../target/release/kod", "server.js"],
    cwd=os.path.dirname(os.path.abspath(__file__)),
    env=env,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True
)

time.sleep(1.0)

try:
    # 1. Test GET /
    print("Testing GET / ...")
    req = urllib.request.urlopen(f"http://127.0.0.1:{PORT}/", timeout=3)
    body = req.read().decode('utf-8')
    status = req.status
    print(f"Status: {status}, Body: {body}")
    assert status == 200, f"Expected 200, got {status}"
    data = json.loads(body)
    assert data.get("status") == "ok", f"Unexpected payload: {data}"

    # 2. Test GET /users/42?filter=active
    print("Testing GET /users/42?filter=active ...")
    req2 = urllib.request.urlopen(f"http://127.0.0.1:{PORT}/users/42?filter=active", timeout=3)
    body2 = req2.read().decode('utf-8')
    status2 = req2.status
    print(f"Status: {status2}, Body: {body2}")
    assert status2 == 200, f"Expected 200, got {status2}"
    data2 = json.loads(body2)
    assert data2.get("userId") == "42", f"Expected userId 42, got {data2.get('userId')}"
    assert data2.get("query", {}).get("filter") == "active", f"Expected filter active, got {data2.get('query')}"
    assert data2.get("logged") is True, "Expected logger middleware to run"

    print("\n>>> ALL POLKA TESTS PASSED CLEANLY ON KODKODJS! <<<")
except Exception as e:
    print(f"Test failed with error: {e}")
    if proc.poll() is not None:
        out, err = proc.communicate()
        print(f"STDOUT:\n{out}")
        print(f"STDERR:\n{err}")
    else:
        proc.terminate()
        out, err = proc.communicate(timeout=2)
        print(f"Server STDOUT:\n{out}")
        print(f"Server STDERR:\n{err}")
    sys.exit(1)
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=2)
