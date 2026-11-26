const http = require('node:http');

const PORT = Number(process.env.PORT) || 3005;
const server = http.createServer((req, res) => {
  res.writeHead(200, { 'Content-Type': 'application/json' });
  res.end(JSON.stringify({
    handledByWorker: process.workerId,
    pid: process.pid
  }));
});

server.listen(PORT, '127.0.0.1', () => {
  console.log(`Worker ${process.workerId} (PID: ${process.pid}) listening on port ${PORT}`);
});
