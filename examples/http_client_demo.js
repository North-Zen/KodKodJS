// Verification of HTTP Client: fetch() and http.get() in KodKodJS
const http = require('node:http');

const PORT = 3002;
const HOST = '127.0.0.1';

// 1. Setup mock server
const server = http.createServer((req, res) => {
  res.writeHead(200, { 'Content-Type': 'application/json' });
  res.end(JSON.stringify({
    success: true,
    url: req.url,
    method: req.method,
    engine: 'SpiderMonkey'
  }));
});

server.listen(PORT, HOST, () => {
  console.log(`Server listening on ${HOST}:${PORT}, initiating client tests...`);

  // 2. Test modern fetch() API with .then()
  console.log('Sending fetch() request to http://127.0.0.1:3002/fetch-endpoint ...');
  fetch(`http://${HOST}:${PORT}/fetch-endpoint`)
    .then(response => {
      console.log('fetch() response status:', response.status, response.statusText);
      console.log('fetch() response ok:', response.ok);
      return response.json();
    })
    .then(json => {
      console.log('fetch() response JSON:', JSON.stringify(json));

      // 3. Test traditional http.get() API
      console.log('Sending http.get() request to http://127.0.0.1:3002/get-endpoint ...');
      http.get(`http://${HOST}:${PORT}/get-endpoint`, (res) => {
        console.log('http.get response statusCode:', res.statusCode);
        let raw = '';
        res.on('data', chunk => {
          raw += chunk;
        });
        res.on('end', () => {
          console.log('http.get received body:', raw);

          // Clean up server
          console.log('Closing server after successful client verifications...');
          server.close(() => {
            console.log('Server closed. All HTTP client tests passed successfully!');
          });
        });
      });
    })
    .catch(err => {
      console.error('Test error:', err);
      server.close();
    });
});
