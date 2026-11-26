// HTTP Server demo in KodKodJS
const http = require('node:http');

const PORT = 3000;
const HOST = '127.0.0.1';

const server = http.createServer((req, res) => {
  console.log(`[HTTP] ${req.method} ${req.url}`);

  if (req.url === '/health') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ status: 'healthy', uptime: process.uptime ? process.uptime() : 0 }));
    return;
  }

  if (req.method === 'POST') {
    let body = '';
    req.on('data', chunk => {
      body += chunk;
    });
    req.on('end', () => {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({
        message: 'Data received successfully',
        receivedBody: body,
        headers: req.headers
      }));
    });
    return;
  }

  // Default response
  res.writeHead(200, {
    'Content-Type': 'application/json',
    'X-Powered-By': 'KodKodJS (SpiderMonkey)'
  });

  res.end(JSON.stringify({
    runtime: 'KodKodJS',
    engine: 'SpiderMonkey ESR 153',
    message: 'Hello from KodKodJS native HTTP server!',
    url: req.url,
    method: req.method
  }));
});

server.listen(PORT, HOST, () => {
  console.log(`KodKodJS HTTP Server listening on http://${HOST}:${PORT}`);
});
