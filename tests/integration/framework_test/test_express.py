import json
import sys
import urllib.request

from harness import start_framework_server

proc, port = start_framework_server("express_app.js")
print(f"KodKodJS Express server ready on port {port}...")

try:
    req = urllib.request.urlopen(f"http://127.0.0.1:{port}/", timeout=3)
    body = req.read().decode("utf-8")
    assert req.status == 200, f"Expected 200, got {req.status}"
    data = json.loads(body)
    assert data.get("message") == "Hello from Express on KodKodJS!", f"Unexpected payload: {data}"

    req2 = urllib.request.urlopen(f"http://127.0.0.1:{port}/api/users/123?role=admin", timeout=3)
    body2 = req2.read().decode("utf-8")
    assert req2.status == 200, f"Expected 200, got {req2.status}"
    data2 = json.loads(body2)
    assert data2.get("id") == "123", f"Expected id 123, got {data2.get('id')}"
    assert data2.get("query", {}).get("role") == "admin", f"Expected role admin, got {data2.get('query')}"
    assert data2.get("intercepted") is True, "Expected intercepted middleware to run"

    payload = json.dumps({"hello": "world", "count": 42}).encode("utf-8")
    post_req = urllib.request.Request(
        f"http://127.0.0.1:{port}/api/echo",
        data=payload,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    req3 = urllib.request.urlopen(post_req, timeout=3)
    body3 = req3.read().decode("utf-8")
    assert req3.status == 200, f"Expected 200, got {req3.status}"
    data3 = json.loads(body3)
    assert data3.get("received") == {"hello": "world", "count": 42}, f"Unexpected received body: {data3}"
    assert data3.get("intercepted") is True, "Expected intercepted middleware to run"

    print("\n>>> ALL EXPRESS TESTS PASSED CLEANLY ON KODKODJS! <<<")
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
