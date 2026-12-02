const assert = require('node:assert/strict');
const http = require('node:http');
const net = require('node:net');

async function main() {
  const timeline = [];

  const server = http.createServer((req, res) => {
    if (req.url === '/slow') {
      timeline.push('req_start');
      setTimeout(() => {
        timeline.push('req_respond');
        res.writeHead(200, { 'Content-Type': 'text/plain', Connection: 'close' });
        res.end('drained');
      }, 60);
      return;
    }

    if (req.url === '/stream-drain') {
      const chunks = [];
      req.on('data', (c) => chunks.push(c));
      req.on('end', () => {
        timeline.push('stream_end');
        res.writeHead(200, { Connection: 'close' });
        res.end(Buffer.concat(chunks));
      });
      return;
    }

    res.writeHead(200, { Connection: 'close' });
    res.end('ok');
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  assert.equal(server.listening, true);

  let closeEventSeen = false;
  server.on('close', () => {
    closeEventSeen = true;
    timeline.push('event_close');
  });

  // 1. Start slow in-flight request AND streaming request before close()
  const slowRespPromise = fetch(`http://127.0.0.1:${port}/slow`, {
    headers: { Connection: 'close' },
  }).then(async (r) => ({ status: r.status, text: await r.text() }));

  const streamSocketPromise = new Promise((resolve, reject) => {
    const client = net.connect(port, '127.0.0.1', () => {
      client.write(
        'POST /stream-drain HTTP/1.1\r\nHost: 127.0.0.1\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n'
      );
      client.write('5\r\nhello\r\n');
      setTimeout(() => {
        client.write('6\r\n_world\r\n0\r\n\r\n');
      }, 45);
    });
    const out = [];
    client.on('data', (d) => out.push(d));
    client.on('close', () => resolve(Buffer.concat(out).toString('utf8')));
    client.on('error', reject);
  });

  // Wait briefly so both requests have been accepted and are in-flight
  await new Promise((r) => setTimeout(r, 15));
  timeline.push('calling_close');

  const closePromise = new Promise((resolve, reject) => {
    server.close((err) => {
      timeline.push('cb_close');
      if (err) reject(err);
      else resolve();
    });
  });

  assert.equal(server.listening, false);
  assert.equal(closeEventSeen, false, 'close event must not fire while requests are in-flight');

  // 2. New connections while closing must fail cleanly
  const newConnFailed = await new Promise((resolve) => {
    const client = net.connect(port, '127.0.0.1', () => {
      client.destroy();
      resolve(false);
    });
    client.on('error', () => resolve(true));
  });
  assert.equal(newConnFailed, true);

  const [slowResp, rawStreamResp] = await Promise.all([
    slowRespPromise,
    streamSocketPromise,
  ]);
  await closePromise;

  assert.equal(slowResp.status, 200);
  assert.equal(slowResp.text, 'drained');
  assert.ok(rawStreamResp.includes('hello_world'));
  assert.equal(closeEventSeen, true);

  // 3. Ordering: in-flight requests must complete BEFORE close event/callback
  const closeEvIdx = timeline.indexOf('event_close');
  const closeCbIdx = timeline.indexOf('cb_close');
  assert.ok(timeline.indexOf('req_respond') < closeEvIdx);
  assert.ok(timeline.indexOf('stream_end') < closeEvIdx);
  assert.ok(closeEvIdx < closeCbIdx);

  // 4. Calling close() again when not running passes ERR_SERVER_NOT_RUNNING
  const secondErr = await new Promise((resolve) => {
    server.close((err) => resolve(err || null));
  });
  assert.ok(secondErr instanceof Error);
  assert.equal(secondErr.code, 'ERR_SERVER_NOT_RUNNING');

  console.log('HTTP_CLOSE_DRAIN_COMPAT_OK');
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
