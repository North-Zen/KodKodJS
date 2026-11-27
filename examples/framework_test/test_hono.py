import subprocess
import time
import urllib.request
import json
import sys
import os

PORT = 3013
env = os.environ.copy()
env['PORT'] = str(PORT)

print(f"Starting KodKodJS Hono + TypeScript + SQLite server on port {PORT}...")
proc = subprocess.Popen(
    ["../../target/release/kod", "hono_app.ts"],
    cwd=os.path.dirname(os.path.abspath(__file__)),
    env=env,
    stdout=subprocess.PIPE,
    stderr=subprocess.PIPE,
    text=True
)

time.sleep(1.2)

try:
    # 1. Test GET /
    print("Testing GET / ...")
    req = urllib.request.urlopen(f"http://127.0.0.1:{PORT}/", timeout=3)
    body = req.read().decode('utf-8')
    status = req.status
    powered_by = req.headers.get("X-Powered-By")
    print(f"Status: {status}, X-Powered-By: {powered_by}, Body: {body}")
    assert status == 200, f"Expected 200, got {status}"
    assert powered_by == "KodKodJS-Hono", f"Expected X-Powered-By header, got {powered_by}"
    data = json.loads(body)
    assert data.get("message") == "Hello from Hono + TypeScript + SQLite on KodKodJS!", f"Unexpected payload: {data}"

    # 2. Test POST /items
    print("Testing POST /items ...")
    payload = json.dumps({"name": "Elixir", "price": 250}).encode('utf-8')
    post_req = urllib.request.Request(
        f"http://127.0.0.1:{PORT}/items",
        data=payload,
        headers={"Content-Type": "application/json"},
        method="POST"
    )
    req2 = urllib.request.urlopen(post_req, timeout=3)
    body2 = req2.read().decode('utf-8')
    status2 = req2.status
    print(f"Status: {status2}, Body: {body2}")
    assert status2 == 201, f"Expected 201, got {status2}"
    data2 = json.loads(body2)
    created = data2.get("created", {})
    assert created.get("name") == "Elixir" and created.get("price") == 250, f"Unexpected created: {data2}"
    new_id = created.get("id")

    # 3. Test GET /items/:id
    print(f"Testing GET /items/{new_id} ...")
    req3 = urllib.request.urlopen(f"http://127.0.0.1:{PORT}/items/{new_id}", timeout=3)
    body3 = req3.read().decode('utf-8')
    status3 = req3.status
    print(f"Status: {status3}, Body: {body3}")
    assert status3 == 200, f"Expected 200, got {status3}"
    data3 = json.loads(body3)
    item = data3.get("item", {})
    assert item.get("id") == new_id and item.get("name") == "Elixir" and item.get("price") == 250, f"Unexpected item: {data3}"

    print("\n>>> ALL HONO + TYPESCRIPT + SQLITE TESTS PASSED CLEANLY ON KODKODJS! <<<")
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
