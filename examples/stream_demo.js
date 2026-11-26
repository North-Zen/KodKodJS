// Comprehensive node:stream & piping verification
const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');
const stream = require('node:stream');

console.log('=== KodKodJS node:stream & Pipeline Verification ===\n');

try {
// 1. Basic Readable -> Transform -> Writable
console.log('1. Testing Readable -> Transform -> Writable pipeline:');
const src = stream.Readable.from(['KodKodJS ', 'powered by ', 'SpiderMonkey ', 'and Rust!']);
const uppercaseTransform = new stream.Transform({
  transform(chunk, enc, cb) {
    cb(null, chunk.toString().toUpperCase());
  }
});

let accumulated = '';
const dest = new stream.Writable({
  write(chunk, enc, cb) {
    accumulated += chunk.toString();
    cb(null);
  }
});

src.pipe(uppercaseTransform).pipe(dest);

dest.on('finish', () => {
  console.log('   Piped output:', accumulated);
  if (accumulated !== 'KODKODJS POWERED BY SPIDERMONKEY AND RUST!') {
    throw new Error('Pipeline output mismatch');
  }

  // 2. Testing File Streaming & zlib compression pipeline
  console.log('\n2. Testing fs.createReadStream -> zlib.createGzip -> fs.createWriteStream:');
  const testInputPath = path.join(__dirname, 'stream_test_input.txt');
  const testGzPath = path.join(__dirname, 'stream_test_output.txt.gz');

  const testContent = 'Hello streaming world from KodKodJS runtime!\n'.repeat(50);
  fs.writeFileSync(testInputPath, testContent);

  const fileRead = fs.createReadStream(testInputPath);
  const gzipStream = zlib.createGzip();
  const fileWrite = fs.createWriteStream(testGzPath);

  stream.pipeline(fileRead, gzipStream, fileWrite, (err) => {
    if (err) throw err;

    console.log('   File successfully streamed and compressed!');
    const compressedData = fs.readFileSync(testGzPath);
    console.log('   Compressed file size:', compressedData.length, 'bytes (original was', testContent.length, 'bytes)');

    const decompressed = zlib.gunzipSync(compressedData).toString();
    if (decompressed !== testContent) {
      throw new Error('Decompressed streamed data did not match original!');
    }
    console.log('   Verified decompress match: 100% byte identical!');

    // Cleanup temp files
    try {
      if (fs.existsSync(testInputPath)) fs.writeFileSync(testInputPath, '');
      if (fs.existsSync(testGzPath)) fs.writeFileSync(testGzPath, '');
    } catch (_) {}

    console.log('\nAll node:stream and compression pipeline tests passed successfully!');
  });
});
} catch (err) {
  console.error('Caught top-level error:', err, err.stack);
}
