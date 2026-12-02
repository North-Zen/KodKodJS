const assert = require('node:assert');
const { Buffer } = require('node:buffer');

const out = [];

// 1) Multi-width integer & float reads/writes
const numBuf = Buffer.alloc(16);
numBuf.writeUInt8(0xab, 0);
numBuf.writeInt8(-42, 1);
numBuf.writeUInt16LE(0x1234, 2);
numBuf.writeUInt16BE(0x1234, 4);
numBuf.writeInt32LE(-12345678, 6);
numBuf.writeInt32BE(0x11223344, 10);
out.push(
  numBuf.readUInt8(0),
  numBuf.readInt8(1),
  numBuf.readUInt16LE(2),
  numBuf.readUInt16BE(4),
  numBuf.readInt32LE(6),
  numBuf.readInt32BE(10)
);

const floatBuf = Buffer.alloc(12);
floatBuf.writeFloatBE(3.5, 0);
floatBuf.writeDoubleLE(123.75, 4);
out.push(floatBuf.readFloatBE(0), floatBuf.readDoubleLE(4));

// 2) Encodings: utf16le, ucs2, base64url + toString(enc, start, end)
const u16 = Buffer.from('ABC', 'utf16le');
out.push(u16.toString('hex'), u16.toString('ucs2'));
const b64u = Buffer.from([0xfb, 0xff, 0xbf]);
const b64uStr = b64u.toString('base64url');
out.push(b64uStr, Buffer.from(b64uStr, 'base64url').toString('hex'));

const sub = Buffer.from('hello world');
out.push(sub.toString('utf8', 6, 11));

// 3) write, copy, equals, compare, indexOf, includes, alloc(n, fill)
const wBuf = Buffer.alloc(10, 'ab');
out.push(wBuf.toString('utf8'));
const written = wBuf.write('Z😀', 2, 4, 'utf8'); // fits 'Z' only (1 byte), does not split 4-byte emoji
out.push(written, wBuf.toString('utf8', 0, 3));

const dst = Buffer.alloc(5, 0);
const copied = sub.copy(dst, 1, 6, 10);
out.push(copied, dst.toString('hex'));

out.push(
  Buffer.from('abc').equals(Buffer.from('abc')),
  Buffer.from('abc').equals(Buffer.from('abd')),
  Buffer.from('abc').compare(Buffer.from('abd')),
  Buffer.compare(Buffer.from('abd'), Buffer.from('abc')),
  sub.indexOf('world'),
  sub.indexOf('missing'),
  sub.includes('ell')
);

// 4) Invalid UTF-8 replacement with U+FFFD
const invalidUtf8 = Buffer.from([0x61, 0xff, 0xe2, 0x82, 0x62, 0xed, 0xa0, 0x80, 0x63]);
const decoded = invalidUtf8.toString('utf8');
out.push(decoded.length);
for (let i = 0; i < decoded.length; i++) {
  out.push(decoded.charCodeAt(i).toString(16));
}

assert.strictEqual(Buffer.isEncoding('utf16le'), true);
assert.strictEqual(Buffer.isEncoding('base64url'), true);
assert.strictEqual(Buffer.isEncoding('ucs2'), true);

for (const v of out) {
  console.log(String(v));
}
