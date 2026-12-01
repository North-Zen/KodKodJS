import json
import sys
import urllib.request

from harness import start_framework_server

proc, port = start_framework_server("hono_app.ts")
print(f"KodKodJS Hono + TypeScript + SQLite server ready on port {port}...")

try:
    req = urllib.request.urlopen(f"http://127.0.0.1:{port}/", timeout=3)
    body = req.read().decode("utf-8")
    powered_by = req.headers.get("X-Powered-By")
    assert req.status == 200, f"Expected 200, got {req.status}"
    assert powered_by == "KodKodJS-Hono", f"Expected X-Powered-By header, got {powered_by}"
    data = json.loads(body)
    assert data.get("message") == "Hello from Hono + TypeScript + SQLite on KodKodJS!", f"Unexpected payload: {data}"

    payload = json.dumps({"name": "Elixir", "price": 250}).encode("utf-8")
    post_req = urllib.request.Request(
        f"http://127.0.0.1:{port}/items",
        data=payload,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    req2 = urllib.request.urlopen(post_req, timeout=3)
    body2 = req2.read().decode("utf-8")
    assert req2.status == 201, f"Expected 201, got {req2.status}"
    data2 = json.loads(body2)
    created = data2.get("created", {})
    assert created.get("name") == "Elixir" and created.get("price") == 250, f"Unexpected created: {data2}"
    new_id = created.get("id")

    req3 = urllib.request.urlopen(f"http://127.0.0.1:{port}/items/{new_id}", timeout=3)
    body3 = req3.read().decode("utf-8")
    assert req3.status == 200, f"Expected 200, got {req3.status}"
    data3 = json.loads(body3)
    item = data3.get("item", {})
    assert item.get("id") == new_id and item.get("name") == "Elixir" and item.get("price") == 250, f"Unexpected item: {data3}"

    print("\n>>> ALL HONO + TYPESCRIPT + SQLITE TESTS PASSED CLEANLY ON KODKODJS! <<<")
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
