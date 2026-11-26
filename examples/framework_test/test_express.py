import subprocess
import time
import urllib.request
import json
import sys
import os

PORT = 3012
env = os.environ.copy()
env['PORT'] = str(PORT)

print(f"Starting KodKodJS Express server on port {PORT}...")
proc = subprocess.Popen(
    ["../../target/release/kod", "express_app.js"],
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
    assert data.get("message") == "Hello from Express on KodKodJS!", f"Unexpected payload: {data}"

    # 2. Test GET /api/users/123?role=admin
    print("Testing GET /api/users/123?role=admin ...")
    req2 = urllib.request.urlopen(f"http://127.0.0.1:{PORT}/api/users/123?role=admin", timeout=3)
    body2 = req2.read().decode('utf-8')
    status2 = req2.status
    print(f"Status: {status2}, Body: {body2}")
    assert status2 == 200, f"Expected 200, got {status2}"
    data2 = json.loads(body2)
    assert data2.get("id") == "123", f"Expected id 123, got {data2.get('id')}"
    assert data2.get("query", {}).get("role") == "admin", f"Expected role admin, got {data2.get('query')}"
    assert data2.get("intercepted") is True, "Expected intercepted middleware to run"

    # 3. Test POST /api/echo with JSON body
    print("Testing POST /api/echo ...")
    payload = json.dumps({"hello": "world", "count": 42}).encode('utf-8')
    post_req = urllib.request.Request(
        f"http://127.0.0.1:{PORT}/api/echo",
        data=payload,
        headers={"Content-Type": "application/json"},
        method="POST"
    )
    req3 = urllib.request.urlopen(post_req, timeout=3)
    body3 = req3.read().decode('utf-8')
    status3 = req3.status
    print(f"Status: {status3}, Body: {body3}")
    assert status3 == 200, f"Expected 200, got {status3}"
    data3 = json.loads(body3)
    assert data3.get("received") == {"hello": "world", "count": 42}, f"Unexpected received body: {data3}"
    assert data3.get("intercepted") is True, "Expected intercepted middleware to run"

    print("\n>>> ALL EXPRESS TESTS PASSED CLEANLY ON KODKODJS! <<<")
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
