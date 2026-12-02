const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const dns = require('node:dns');
const { Worker } = require('node:worker_threads');

async function main() {
  // 1. timingSafeEqual length mismatch throws RangeError ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH
  assert.throws(
    () => crypto.timingSafeEqual(Buffer.from('ab'), Buffer.from('abcd')),
    (err) => err instanceof RangeError && err.code === 'ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH'
  );
  assert.equal(crypto.timingSafeEqual(Buffer.from('abcd'), Buffer.from('abcd')), true);
  assert.equal(crypto.timingSafeEqual(Buffer.from('abcd'), Buffer.from('abce')), false);

  // 2. Cipheriv.update returns incremental ciphertext before final()
  const key = Buffer.alloc(32, 0x11);
  const ivCbc = Buffer.alloc(16, 0x22);
  const cipherCbc = crypto.createCipheriv('aes-256-cbc', key, ivCbc);
  const cbcU1 = cipherCbc.update(Buffer.alloc(20, 0x41));
  const cbcU2 = cipherCbc.update(Buffer.alloc(12, 0x42));
  const cbcF = cipherCbc.final();
  assert.equal(cbcU1.length, 16);
  assert.equal(cbcU2.length, 16);
  assert.equal(cbcF.length, 16);
  const decipherCbc = crypto.createDecipheriv('aes-256-cbc', key, ivCbc);
  const ptCbc = Buffer.concat([decipherCbc.update(Buffer.concat([cbcU1, cbcU2, cbcF])), decipherCbc.final()]);
  assert.equal(ptCbc.length, 32);

  const ivGcm = Buffer.alloc(12, 0x33);
  const cipherGcm = crypto.createCipheriv('aes-256-gcm', key, ivGcm);
  const gcmU = cipherGcm.update(Buffer.from('hello world'));
  const gcmF = cipherGcm.final();
  assert.equal(gcmU.length, 11);
  assert.equal(gcmF.length, 0);
  const tag = cipherGcm.getAuthTag();
  const decipherGcm = crypto.createDecipheriv('aes-256-gcm', key, ivGcm);
  decipherGcm.setAuthTag(tag);
  const decGcm = Buffer.concat([decipherGcm.update(Buffer.concat([gcmU, gcmF])), decipherGcm.final()]);
  assert.equal(decGcm.toString('utf8'), 'hello world');

  // 3. Async non-blocking dns.lookup
  const dnsRes = await new Promise((resolve, reject) => {
    dns.lookup('localhost', (err, address, family) => {
      if (err) reject(err);
      else resolve({ address, family });
    });
  });
  assert.ok(dnsRes.address === '127.0.0.1' || dnsRes.address === '::1');
  assert.ok(dnsRes.family === 4 || dnsRes.family === 6);

  // 4. worker.terminate() stops busy infinite-loop worker promptly
  const termExitCode = await new Promise((resolve) => {
    const w = new Worker('while (true) {}', { eval: true });
    w.on('exit', (code) => resolve(code));
    w.once('online', () => {
      setTimeout(() => {
        w.terminate();
      }, 15);
    });
  });
  assert.equal(termExitCode, 1);

  console.log('TASK_6_10_COMPAT_OK');
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
