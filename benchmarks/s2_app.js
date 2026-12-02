// Scenario S2 server: runs unchanged on KodKodJS and Node (only `node:http`).
// Each request allocates a small object graph and serializes it (~3 KB response),
// so the runtime has real per-request garbage to collect.
const http = require('node:http');

const port = Number(process.env.PORT || 3000);

http
  .createServer((req, res) => {
    const items = [];
    for (let i = 0; i < 40; i++) {
      items.push({ id: i, name: 'item-' + i, tags: ['a', 'b', 'c'], score: Math.random() });
    }
    const body = JSON.stringify({ ok: true, items });
    res.setHeader('content-type', 'application/json');
    res.setHeader('content-length', Buffer.byteLength(body));
    res.end(body);
  })
  .listen(port, '0.0.0.0');
