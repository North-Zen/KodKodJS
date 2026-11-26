// Comprehensive node:dns verification
const dns = require('node:dns');

console.log('=== KodKodJS node:dns Verification ===\n');

// 1. Callback lookup
dns.lookup('127.0.0.1', (err, address, family) => {
  if (err) throw err;
  console.log('1. dns.lookup("127.0.0.1"):', address, `(IPv${family})`);
  if (address !== '127.0.0.1' || family !== 4) {
    throw new Error('Unexpected lookup address');
  }

  // 2. Lookup with all: true
  dns.lookup('127.0.0.1', { all: true }, (err, results) => {
    if (err) throw err;
    console.log('2. dns.lookup with all: true:', JSON.stringify(results));
    if (!Array.isArray(results) || results.length === 0) {
      throw new Error('Expected array of results');
    }

    // 3. dns.resolve4
    dns.resolve4('127.0.0.1', (err, addresses) => {
      if (err) throw err;
      console.log('3. dns.resolve4("127.0.0.1"):', addresses);
      if (!addresses.includes('127.0.0.1')) {
        throw new Error('resolve4 missing expected IP');
      }

      // 4. Promises API
      dns.promises.lookup('127.0.0.1')
        .then(({ address, family }) => {
          console.log('4. dns.promises.lookup("127.0.0.1"):', address, `(IPv${family})`);
          console.log('\nAll node:dns tests passed successfully!');
        })
        .catch(err => {
          console.error('Promise lookup failed:', err);
          process.exit(1);
        });
    });
  });
});
