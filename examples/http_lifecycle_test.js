// HTTP Server Lifecycle test (start -> serve -> close -> clean process exit)
const http = require('node:http');

const server = http.createServer((req, res) => {
  console.log(`[Lifecycle Test] Received ${req.method} ${req.url}`);
  res.writeHead(200, { 'Content-Type': 'text/plain' });
  res.end('OK');

  console.log('[Lifecycle Test] Closing server...');
  server.close(() => {
    console.log('[Lifecycle Test] Server closed event fired.');
  });
});

server.listen(3001, () => {
  console.log('[Lifecycle Test] Server listening on http://127.0.0.1:3001');
});
