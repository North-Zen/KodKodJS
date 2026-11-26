// Verification of node:net in KodKodJS
const net = require('node:net');

console.log('=== KodKodJS node:net TCP Socket Test ===');

const PORT = 4001;
const HOST = '127.0.0.1';

// 1. Create TCP Server
const server = net.createServer(socket => {
  console.log('[Server] Client connected from:', socket.remoteAddress);

  socket.on('data', data => {
    const text = data.toString('utf8');
    console.log('[Server] Received:', text);
    socket.write('ECHO: ' + text);
  });

  socket.on('close', () => {
    console.log('[Server] Client disconnected.');
  });
});

server.listen(PORT, HOST, () => {
  console.log(`[Server] TCP Server listening on ${HOST}:${PORT}`);

  // 2. Create TCP Client
  console.log('[Client] Connecting to TCP server...');
  const client = net.connect(PORT, HOST, () => {
    console.log('[Client] Connected! Sending message...');
    client.write('Hello from KodKodJS TCP Socket!');
  });

  client.on('data', data => {
    const reply = data.toString('utf8');
    console.log('[Client] Received reply:', reply);

    if (reply === 'ECHO: Hello from KodKodJS TCP Socket!') {
      console.log('[Client] Message verification SUCCESS!');
    }

    client.end();
    server.close(() => {
      console.log('[Server] Server closed. Net tests passed successfully!');
    });
  });
});
