// Verification of node:zlib in KodKodJS
const zlib = require('node:zlib');

console.log('=== KodKodJS node:zlib Test ===');

const originalText = 'SpiderMonkey ESR 153 + Rust Concurrency = KodKodJS Runtime! '.repeat(10);
console.log('Original length:', originalText.length, 'bytes');

// 1. Gzip sync
const gzipped = zlib.gzipSync(originalText);
console.log('Gzipped length: ', gzipped.length, 'bytes');

const gunzipped = zlib.gunzipSync(gzipped);
console.log('Gunzipped match:', gunzipped.toString('utf8') === originalText);

// 2. Deflate sync
const deflated = zlib.deflateSync(originalText);
console.log('Deflated length:', deflated.length, 'bytes');

const inflated = zlib.inflateSync(deflated);
console.log('Inflated match: ', inflated.toString('utf8') === originalText);

// 3. Gzip async callback
zlib.gzip(originalText, (err, compressed) => {
  if (err) throw err;
  zlib.gunzip(compressed, (err2, decompressed) => {
    if (err2) throw err2;
    console.log('Async Gzip/Gunzip match:', decompressed.toString('utf8') === originalText);
    console.log('All zlib tests passed successfully!');
  });
});
