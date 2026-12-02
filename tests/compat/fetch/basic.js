const assert = require('node:assert/strict');
const http = require('node:http');

async function main() {
  // 1. Headers, Request, Response, AbortSignal basics
  const h = new Headers([
    ['X-Test', 'one'],
    ['x-test', 'two'],
  ]);
  assert.equal(h.get('X-TEST'), 'one, two');

  const ab = AbortSignal.abort('stop_now');
  assert.equal(ab.aborted, true);
  assert.equal(ab.reason, 'stop_now');

  const srv = http.createServer((req, res) => {
    if (req.url === '/json' && req.method === 'POST') {
      const chunks = [];
      req.on('data', (c) => chunks.push(c));
      req.on('end', () => {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        res.writeHead(200, {
          'Content-Type': 'application/json',
          Connection: 'close',
        });
        res.end(JSON.stringify({ ok: true, echo: parsed }));
      });
      return;
    }

    if (req.url === '/redirect-302') {
      res.writeHead(302, { Location: '/target', Connection: 'close' });
      res.end();
      return;
    }

    if (req.url === '/redirect-307') {
      res.writeHead(307, { Location: '/target', Connection: 'close' });
      res.end();
      return;
    }

    if (req.url === '/target') {
      const chunks = [];
      req.on('data', (c) => chunks.push(c));
      req.on('end', () => {
        res.writeHead(200, {
          'Content-Type': 'application/json',
          Connection: 'close',
        });
        res.end(
          JSON.stringify({
            method: req.method,
            body: Buffer.concat(chunks).toString('utf8'),
          })
        );
      });
      return;
    }

    if (req.url === '/slow') {
      setTimeout(() => {
        if (!res.headersSent) {
          res.writeHead(200, { Connection: 'close' });
          res.end('too_late');
        }
      }, 250);
      return;
    }

    res.writeHead(404, { Connection: 'close' });
    res.end('not found');
  });

  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const { port } = srv.address();
  const baseUrl = `http://127.0.0.1:${port}`;

  try {
    // 2. fetch POST JSON
    const req = new Request(`${baseUrl}/json`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Connection: 'close' },
      body: JSON.stringify({ n: 42 }),
    });
    const rJson = await fetch(req);
    assert.equal(rJson.status, 200);
    assert.equal(rJson.ok, true);
    assert.deepEqual(await rJson.json(), { ok: true, echo: { n: 42 } });

    // 3. 302 downgrades POST to GET without body
    const r302 = await fetch(`${baseUrl}/redirect-302`, {
      method: 'POST',
      headers: { Connection: 'close' },
      body: 'secret_body',
    });
    assert.deepEqual(await r302.json(), { method: 'GET', body: '' });

    // 4. 307 preserves POST method and body
    const r307 = await fetch(`${baseUrl}/redirect-307`, {
      method: 'POST',
      headers: { Connection: 'close' },
      body: 'keep_me',
    });
    assert.deepEqual(await r307.json(), { method: 'POST', body: 'keep_me' });

    // 5. AbortController rejects pre-aborted & in-flight fetch
    const preAc = new AbortController();
    preAc.abort(new Error('pre_aborted'));
    await assert.rejects(
      fetch(`${baseUrl}/json`, { signal: preAc.signal }),
      (err) => err && err.message === 'pre_aborted'
    );

    const inflightAc = new AbortController();
    setTimeout(() => inflightAc.abort(new Error('aborted_inflight')), 20);
    await assert.rejects(
      fetch(`${baseUrl}/slow`, {
        headers: { Connection: 'close' },
        signal: inflightAc.signal,
      }),
      (err) => err && err.message === 'aborted_inflight'
    );
  } finally {
    await new Promise((resolve) => srv.close(resolve));
  }

  console.log('FETCH_COMPAT_OK');
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
