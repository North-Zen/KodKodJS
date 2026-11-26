// Verification demo for node:crypto in KodKodJS
const crypto = require('node:crypto');

console.log('=== KodKodJS node:crypto Test ===');

// 1. Hashing (SHA256, SHA512, MD5)
const data = 'KodKodJS SpiderMonkey Concurrency';

const sha256 = crypto.createHash('sha256').update(data).digest('hex');
console.log('SHA-256:', sha256);

const sha512 = crypto.createHash('sha512').update(data).digest('hex');
console.log('SHA-512:', sha512);

const md5 = crypto.createHash('md5').update(data).digest('hex');
console.log('MD5:    ', md5);

// 2. Random bytes (Sync & Async)
const rnd16 = crypto.randomBytes(16);
console.log('Random 16 bytes (hex):', rnd16.toString('hex'));
console.log('Random bytes length:  ', rnd16.length);

crypto.randomBytes(8, (err, buf) => {
  if (err) throw err;
  console.log('Async Random 8 bytes: ', buf.toString('hex'));
});

// 3. Random UUID
const uuid1 = crypto.randomUUID();
const uuid2 = crypto.randomUUID();
console.log('UUID 1: ', uuid1);
console.log('UUID 2: ', uuid2);
console.log('UUIDs different:', uuid1 !== uuid2);

console.log('Crypto tests passed!');
