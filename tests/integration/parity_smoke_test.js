// Comprehensive Node.js / Bun Parity Test for KodKodJS
const assert = require('node:assert');
const url = require('node:url');
const { StringDecoder } = require('node:string_decoder');
const querystring = require('node:querystring');
const tty = require('node:tty');
const dc = require('node:diagnostics_channel');
const timers = require('node:timers');
const timersPromises = require('node:timers/promises');
const { Buffer } = require('node:buffer');

console.log('=== KodKodJS Node.js & Bun Parity Test ===');

// 1. WHATWG Globals
console.log('1. Checking WHATWG Globals...');
assert.strictEqual(typeof TextEncoder, 'function');
assert.strictEqual(typeof TextDecoder, 'function');
assert.strictEqual(typeof btoa, 'function');
assert.strictEqual(typeof atob, 'function');
assert.strictEqual(typeof queueMicrotask, 'function');
assert.strictEqual(typeof setImmediate, 'function');
assert.strictEqual(typeof clearImmediate, 'function');
assert.strictEqual(typeof process.nextTick, 'function');

const encoder = new TextEncoder();
const decoder = new TextDecoder();
const encoded = encoder.encode('KodKodJS');
assert.strictEqual(decoder.decode(encoded), 'KodKodJS');
assert.strictEqual(btoa('Hello'), 'SGVsbG8=');
assert.strictEqual(atob('SGVsbG8='), 'Hello');

// 2. Buffer & Base64
console.log('2. Checking Buffer & Base64...');
const buf = Buffer.from('KodKodJS Parity');
assert.strictEqual(Buffer.byteLength('KodKodJS Parity'), 15);
assert.strictEqual(buf.toString('base64'), 'S29kS29kSlMgUGFyaXR5');
assert.strictEqual(Buffer.from('S29kS29kSlMgUGFyaXR5', 'base64').toString('utf8'), 'KodKodJS Parity');

// 3. WHATWG URL & node:url
console.log('3. Checking URL & URLSearchParams...');
const myUrl = new URL('https://example.com:8080/path/test?name=kodkod#anchor');
assert.strictEqual(myUrl.hostname, 'example.com');
assert.strictEqual(myUrl.port, '8080');
assert.strictEqual(myUrl.pathname, '/path/test');
assert.strictEqual(myUrl.searchParams.get('name'), 'kodkod');
assert.strictEqual(url.fileURLToPath('file:///tmp/kodkod.txt'), '/tmp/kodkod.txt');

// 4. StringDecoder
console.log('4. Checking StringDecoder multi-byte chunking...');
const sd = new StringDecoder('utf8');
const euroBytes = Buffer.from('€'); // [0xE2, 0x82, 0xAC]
assert.strictEqual(sd.write(euroBytes.slice(0, 1)), '');
assert.strictEqual(sd.write(euroBytes.slice(1)), '€');

// 5. QueryString
console.log('5. Checking querystring...');
const parsedQs = querystring.parse('foo=bar&baz=qux&arr=1&arr=2');
assert.strictEqual(parsedQs.foo, 'bar');
assert.deepStrictEqual(parsedQs.arr, ['1', '2']);
assert.strictEqual(querystring.stringify({ a: '1', b: '2' }), 'a=1&b=2');

// 6. Diagnostics Channel
console.log('6. Checking diagnostics_channel...');
let dcReceived = null;
const ch = dc.channel('test:channel');
ch.subscribe((msg, name) => {
  dcReceived = { msg, name };
});
ch.publish({ event: 'ping' });
assert.deepStrictEqual(dcReceived, { msg: { event: 'ping' }, name: 'test:channel' });

// 7. TTY
console.log('7. Checking tty...');
assert.strictEqual(typeof tty.isatty, 'function');

// 8. Timers Promises (with native async/await!)
console.log('8. Checking timers/promises with async/await...');
async function testTimers() {
  const val = await timersPromises.setTimeout(20, 'timer_ok');
  assert.strictEqual(val, 'timer_ok');
  console.log('Timers promises + async/await completed successfully!');
  console.log('\n>>> ALL 8 CORE PARITY MODULES VERIFIED 100% CLEAN! <<<');
}

testTimers();
