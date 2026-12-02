const assert = require('node:assert');
const { Readable, Writable } = require('node:stream');

const events = [];

// 1) Readable byte-based highWaterMark
const r = new Readable({ highWaterMark: 10, read() {} });
assert.strictEqual(r.push('12345'), true);   // 5 < 10 -> true
assert.strictEqual(r.push('1234'), true);    // 9 < 10 -> true
assert.strictEqual(r.push('ab'), false);     // 11 >= 10 -> false

// 2) Writable byte-based highWaterMark & selective 'drain'
const w = new Writable({
  highWaterMark: 10,
  write(chunk, enc, cb) {
    events.push('write:' + chunk.length);
    setTimeout(cb, 5);
  }
});
w.on('drain', () => events.push('drain'));

events.push('r1:' + w.write('12345')); // 5 < 10 -> true
events.push('r2:' + w.write('1234'));  // 9 < 10 -> true
events.push('r3:' + w.write('ab'));    // 11 >= 10 -> false (triggers drain)

setTimeout(() => {
  const w2 = new Writable({
    highWaterMark: 10,
    write(chunk, enc, cb) {
      setTimeout(cb, 5);
    }
  });
  let w2Drain = 0;
  w2.on('drain', () => {
    w2Drain++;
  });
  const ok1 = w2.write('abc'); // 3 < 10 -> never needed drain!
  setTimeout(() => {
    events.push('w2_ok1:' + ok1 + ',drain:' + w2Drain);
    console.log(events.join('|'));
  }, 30);
}, 40);
