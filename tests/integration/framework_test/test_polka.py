import json
import sys
import urllib.request

from harness import start_framework_server

proc, port = start_framework_server("server.js")
print(f"KodKodJS Polka server ready on port {port}...")

try:
    req = urllib.request.urlopen(f"http://127.0.0.1:{port}/", timeout=3)
    body = req.read().decode("utf-8")
    assert req.status == 200, f"Expected 200, got {req.status}"
    data = json.loads(body)
    assert data.get("status") == "ok", f"Unexpected payload: {data}"

    req2 = urllib.request.urlopen(f"http://127.0.0.1:{port}/users/42?filter=active", timeout=3)
    body2 = req2.read().decode("utf-8")
    assert req2.status == 200, f"Expected 200, got {req2.status}"
    data2 = json.loads(body2)
    assert data2.get("userId") == "42", f"Expected userId 42, got {data2.get('userId')}"
    assert data2.get("query", {}).get("filter") == "active", f"Expected filter active, got {data2.get('query')}"
    assert data2.get("logged") is True, "Expected logger middleware to run"

    print("\n>>> ALL POLKA TESTS PASSED CLEANLY ON KODKODJS! <<<")
except Exception as e:
    print(f"Test failed with error: {e}")
    if proc.poll() is None:
        proc.terminate()
    out, err = proc.communicate(timeout=2)
    print(f"STDOUT:\n{out}\nSTDERR:\n{err}")
    sys.exit(1)
finally:
    if proc.poll() is None:
        proc.terminate()
        proc.wait(timeout=2)
