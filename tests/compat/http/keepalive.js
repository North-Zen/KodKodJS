const assert = require('node:assert/strict');
const http = require('node:http');
const net = require('node:net');

async function main() {
  let hits = 0;
  const server = http.createServer((req, res) => {
    hits += 1;
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      const payload = `${hits}:${req.method}:${req.url}:${Buffer.concat(chunks).toString('utf8')}`;
      const closeAfter = req.url === '/last';
      const headers = {
        'Content-Type': 'text/plain',
        'Content-Length': String(Buffer.byteLength(payload)),
      };
      if (closeAfter) {
        headers.Connection = 'close';
      }
      res.writeHead(200, headers);
      res.end(payload);
    });
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();

  const responses = await new Promise((resolve, reject) => {
    const sock = net.connect(port, '127.0.0.1', () => {
      sock.write('GET /first HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n');
    });

    let stage = 0;
    let buf = '';
    const collected = [];

    sock.on('data', (chunk) => {
      buf += chunk.toString('utf8');
      while (true) {
        const sep = buf.indexOf('\r\n\r\n');
        if (sep === -1) break;
        const head = buf.slice(0, sep);
        const match = /content-length:\s*(\d+)/i.exec(head);
        assert.ok(match, `expected Content-Length in keep-alive response: ${head}`);
        const len = Number(match[1]);
        if (buf.length < sep + 4 + len) break;
        const body = buf.slice(sep + 4, sep + 4 + len);
        buf = buf.slice(sep + 4 + len);
        collected.push(body);
        stage += 1;
        if (stage === 1) {
          sock.write(
            'POST /second HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 5\r\n\r\nhello'
          );
        } else if (stage === 2) {
          sock.write('GET /last HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n');
        }
      }
    });

    sock.on('close', () => resolve(collected));
    sock.on('error', reject);
  });

  assert.deepEqual(responses, [
    '1:GET:/first:',
    '2:POST:/second:hello',
    '3:GET:/last:',
  ]);

  await new Promise((resolve) => server.close(resolve));
  console.log('HTTP_KEEPALIVE_COMPAT_OK');
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
