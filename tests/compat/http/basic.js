const assert = require('node:assert').strict || require('node:assert');
const http = require('node:http');
const net = require('node:net');

async function run() {
  const seen = [];

  const server = http.createServer((req, res) => {
    if (req.url === '/echo' && req.method === 'POST') {
      const chunks = [];
      req.on('data', (chunk) => chunks.push(chunk));
      req.on('end', () => {
        const received = Buffer.concat(chunks);
        seen.push(Array.from(received));
        res.statusCode = 201;
        res.setHeader('Set-Cookie', ['a=1; Path=/', 'b=2; HttpOnly']);
        res.setHeader('X-Custom', 'ok');
        res.end(Buffer.from([0x00, 0x7f, 0xff, 0x80, 0x41]));
      });
      return;
    }

    if (req.url === '/notfound') {
      res.statusCode = 404;
      res.end('missing');
      return;
    }

    if (req.url === '/timeout') {
      req.socket.setTimeout(25, () => {
        req.socket.destroy();
      });
      return;
    }

    res.statusCode = 200;
    res.end('ok');
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  assert.ok(port > 0);
  const baseUrl = `http://127.0.0.1:${port}`;

  // 1. Binary POST + chunked binary response + multi-value Set-Cookie + 201 Created
  const payload = new Uint8Array([0x00, 0xff, 0xfe, 0x42, 0x81]);
  const resp1 = await fetch(`${baseUrl}/echo`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/octet-stream' },
    body: payload,
  });
  assert.equal(resp1.status, 201);
  assert.equal(resp1.statusText, 'Created');
  assert.deepEqual(resp1.headers.getSetCookie(), ['a=1; Path=/', 'b=2; HttpOnly']);
  assert.equal(resp1.headers.get('x-custom'), 'ok');
  const buf1 = new Uint8Array(await resp1.arrayBuffer());
  assert.deepEqual(Array.from(buf1), [0x00, 0x7f, 0xff, 0x80, 0x41]);
  assert.deepEqual(seen[0], [0x00, 0xff, 0xfe, 0x42, 0x81]);

  // 2. Canonical 404 Not Found
  const resp404 = await fetch(`${baseUrl}/notfound`);
  assert.equal(resp404.status, 404);
  assert.equal(resp404.statusText, 'Not Found');
  assert.equal(await resp404.text(), 'missing');

  // 3. Transfer-Encoding: chunked request via raw TCP socket
  const rawChunkedResp = await new Promise((resolve, reject) => {
    const client = net.connect(port, '127.0.0.1', () => {
      client.write(
        'POST /echo HTTP/1.1\r\nHost: 127.0.0.1\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n'
      );
      client.write('3\r\nabc\r\n');
      setTimeout(() => {
        client.write('2\r\nde\r\n0\r\n\r\n');
      }, 15);
    });
    const out = [];
    client.on('data', (d) => out.push(d));
    client.on('close', () => resolve(Buffer.concat(out).toString('latin1')));
    client.on('error', reject);
  });
  assert.ok(rawChunkedResp.startsWith('HTTP/1.1 201 Created\r\n'));
  assert.deepEqual(seen[1], [97, 98, 99, 100, 101]);

  // 4. socket.setTimeout + socket.destroy closes connection cleanly
  const closedByServer = await new Promise((resolve, reject) => {
    const client = net.connect(port, '127.0.0.1', () => {
      client.write('GET /timeout HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n');
    });
    const timer = setTimeout(() => reject(new Error('timeout destroy took too long')), 1000);
    client.on('close', () => {
      clearTimeout(timer);
      resolve(true);
    });
    client.on('error', () => {
      clearTimeout(timer);
      resolve(true);
    });
  });
  assert.equal(closedByServer, true);

  await new Promise((resolve) => server.close(resolve));
  console.log('HTTP_COMPAT_OK');
}

run().catch((err) => {
  console.error(err);
  process.exit(1);
});
