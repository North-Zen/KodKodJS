// S1 Benchmark Application (Portable across Node.js and KodKodJS)
// Scenario: API HTTP JSON + File Read + Password Hash (CPU + I/O bound)

const http = require('node:http');
const fs = require('node:fs');
const crypto = require('node:crypto');
const os = require('node:os');
const path = require('node:path');

const PORT = Number(process.env.PORT) || 3000;
const HOST = '127.0.0.1';

// Prepare a mock salt file in OS temp dir (do not write into repo)
const saltPath = path.join(os.tmpdir(), 'kod_bench_mock_salt.txt');
if (!fs.existsSync(saltPath)) {
  fs.writeFileSync(saltPath, 'KODKOD_SECRET_SALT_2026_SPIDERMONKEY');
}

const server = http.createServer((req, res) => {
  if (req.method === 'POST' && req.url === '/auth') {
    let body = '';
    req.on('data', chunk => {
      body += chunk;
    });

    req.on('end', () => {
      // 1. Read salt file from disk
      const salt = fs.readFileSync(saltPath, 'utf8');

      // 2. Parse payload
      let user = 'anonymous';
      let pass = 'default';
      try {
        const parsed = JSON.parse(body);
        user = parsed.username || user;
        pass = parsed.password || pass;
      } catch (_) {}

      // 3. Compute CPU-bound SHA-256 hash
      const hash = crypto
        .createHash('sha256')
        .update(pass + ':' + salt)
        .digest('hex');

      // 4. Generate UUID token
      const token = crypto.randomUUID();

      // 5. Send JSON response
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({
        authenticated: true,
        user,
        token,
        hash
      }));
    });
    return;
  }

  res.writeHead(404, { 'Content-Type': 'text/plain' });
  res.end('Not Found');
});

server.listen(PORT, HOST, () => {
  console.log(`S1 App listening on http://${HOST}:${PORT}`);
});
