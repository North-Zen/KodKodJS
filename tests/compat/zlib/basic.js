const assert = require('node:assert/strict');
const zlib = require('node:zlib');

async function main() {
  const textPayload = Buffer.from('KodKodJS production zlib test! '.repeat(20), 'utf8');
  const binaryPayload = Buffer.from([0x00, 0x01, 0x7f, 0x80, 0xfe, 0xff, 0x41, 0x00]);

  // 1. gzipSync / gunzipSync
  const gzText = zlib.gzipSync(textPayload);
  assert.ok(gzText.length > 0 && gzText.length < textPayload.length);
  assert.deepEqual(zlib.gunzipSync(gzText), textPayload);

  const gzBin = zlib.gzipSync(binaryPayload);
  assert.deepEqual(zlib.gunzipSync(gzBin), binaryPayload);

  // 2. deflateSync / inflateSync
  const defText = zlib.deflateSync(textPayload);
  assert.deepEqual(zlib.inflateSync(defText), textPayload);
  assert.deepEqual(zlib.inflateSync(zlib.deflateSync(binaryPayload)), binaryPayload);

  // 3. Async gzip / gunzip callbacks
  const asyncOut = await new Promise((resolve, reject) => {
    zlib.gzip(binaryPayload, (err, compressed) => {
      if (err) return reject(err);
      zlib.gunzip(compressed, (err2, decompressed) => {
        if (err2) return reject(err2);
        resolve(decompressed);
      });
    });
  });
  assert.deepEqual(asyncOut, binaryPayload);

  // 4. Streaming createGzip / createGunzip
  const streamOut = await new Promise((resolve, reject) => {
    const gz = zlib.createGzip();
    const gunz = zlib.createGunzip();
    const chunks = [];
    gunz.on('data', (c) => chunks.push(c));
    gunz.on('end', () => resolve(Buffer.concat(chunks)));
    gunz.on('error', reject);
    gz.on('error', reject);
    gz.pipe(gunz);
    gz.write(Buffer.from('part1-'));
    gz.end(Buffer.from('part2'));
  });
  assert.equal(streamOut.toString('utf8'), 'part1-part2');

  // 5. Corrupt input and maxOutputLength both reject/throw
  assert.throws(() => zlib.gunzipSync(Buffer.from([0x01, 0x02, 0x03])));
  assert.throws(() => zlib.gunzipSync(gzText, { maxOutputLength: 16 }));

  console.log('ZLIB_COMPAT_OK');
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
