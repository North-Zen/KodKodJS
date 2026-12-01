const assert = require('node:assert');
const fs = require('node:fs');
const tls = require('node:tls');
const https = require('node:https');

const certPath = process.env.KOD_TEST_CERT;
const keyPath = process.env.KOD_TEST_KEY;
const httpsPort = Number(process.env.KOD_HTTPS_PORT || 18443);
const tlsPort = Number(process.env.KOD_TLS_PORT || 18444);

if (!certPath || !keyPath) {
  throw new Error('KOD_TEST_CERT and KOD_TEST_KEY environment variables are required');
}

const cert = fs.readFileSync(certPath, 'utf8');
const key = fs.readFileSync(keyPath, 'utf8');

function testHttps() {
  return new Promise((resolve, reject) => {
    const server = https.createServer({ key, cert }, (req, res) => {
      let body = '';
      req.on('data', (chunk) => {
        body += chunk.toString();
      });
      req.on('end', () => {
        if (req.url === '/hello') {
          res.writeHead(200, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: true, method: req.method, path: req.url }));
        } else if (req.url === '/echo') {
          res.writeHead(200, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ echoed: body, method: req.method }));
        } else {
          res.writeHead(404);
          res.end('not found');
        }
      });
    });

    server.listen(httpsPort, '127.0.0.1', async () => {
      try {
        // 1. https.get with rejectUnauthorized: false
        const getRes = await new Promise((resGet, rejGet) => {
          const req = https.get(
            {
              host: '127.0.0.1',
              port: httpsPort,
              path: '/hello',
              rejectUnauthorized: false
            },
            (res) => {
              let data = '';
              res.on('data', (chunk) => { data += chunk.toString(); });
              res.on('end', () => {
                resGet({ statusCode: res.statusCode, encrypted: res.socket.encrypted, body: JSON.parse(data) });
              });
            }
          );
          req.on('error', rejGet);
        });
        assert.strictEqual(getRes.statusCode, 200);
        assert.strictEqual(getRes.encrypted, true);
        assert.deepStrictEqual(getRes.body, { ok: true, method: 'GET', path: '/hello' });
        console.log('PASS: https.get with self-signed cert');

        // 2. fetch('https://...') with rejectUnauthorized: false
        const fetchRes = await fetch(`https://127.0.0.1:${httpsPort}/echo`, {
          method: 'POST',
          headers: { 'Content-Type': 'text/plain' },
          body: 'hello-https-fetch',
          rejectUnauthorized: false
        });
        assert.strictEqual(fetchRes.status, 200);
        assert.strictEqual(fetchRes.ok, true);
        const fetchJson = await fetchRes.json();
        assert.deepStrictEqual(fetchJson, { echoed: 'hello-https-fetch', method: 'POST' });
        console.log('PASS: fetch(https://...) with self-signed cert');

        // 3. https.request with rejectUnauthorized: true (default) should reject self-signed cert
        let rejected = false;
        try {
          await fetch(`https://127.0.0.1:${httpsPort}/hello`);
        } catch (err) {
          rejected = true;
        }
        assert.strictEqual(rejected, true, 'Self-signed cert must be rejected when rejectUnauthorized is true');
        console.log('PASS: self-signed cert rejected by default');

        server.close(() => {
          resolve();
        });
      } catch (err) {
        server.close();
        reject(err);
      }
    });
  });
}

function testTls() {
  return new Promise((resolve, reject) => {
    const server = tls.createServer({ key, cert }, (socket) => {
      socket.on('data', (chunk) => {
        const msg = chunk.toString();
        socket.write('tls-echo:' + msg);
      });
    });

    server.listen(tlsPort, '127.0.0.1', () => {
      const client = tls.connect(
        {
          host: '127.0.0.1',
          port: tlsPort,
          rejectUnauthorized: false
        },
        () => {
          assert.strictEqual(client.encrypted, true);
          assert.strictEqual(client.authorized, true);
          client.write('ping-tls');
        }
      );

      let received = '';
      client.on('data', (chunk) => {
        received += chunk.toString();
        if (received === 'tls-echo:ping-tls') {
          client.end();
        }
      });

      client.on('close', () => {
        try {
          assert.strictEqual(received, 'tls-echo:ping-tls');
          console.log('PASS: tls.createServer + tls.connect');
          server.close(() => resolve());
        } catch (err) {
          server.close();
          reject(err);
        }
      });

      client.on('error', (err) => {
        server.close();
        reject(err);
      });
    });
  });
}

(async () => {
  try {
    await testHttps();
    await testTls();
    console.log('ALL_HTTPS_TLS_TESTS_PASSED');
  } catch (err) {
    console.error('TEST_FAILED:', err);
    process.exit(1);
  }
})();
