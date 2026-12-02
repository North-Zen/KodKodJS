const { Readable } = require('node:stream');

const log = [];
const note = (s) => log.push(s);
const tick = () => new Promise((r) => setTimeout(r, 5));

function make(chunks, end = true) {
  const r = new Readable({ read() {} });
  for (const c of chunks) r.push(c);
  if (end) r.push(null);
  return r;
}

(async () => {
  // 1) data then end listeners attached synchronously after data was already buffered.
  {
    const r = make(['a', 'b']);
    r.on('data', (c) => note('1:data:' + c));
    r.on('end', () => note('1:end'));
    await tick();
  }

  // 2) listeners attached one microtask late (e.g. after an `await` in a request handler).
  {
    const r = make(['x']);
    await Promise.resolve();
    r.on('data', (c) => note('2:data:' + c));
    r.on('end', () => note('2:end'));
    await tick();
  }

  // 3) empty stream ended before any consumer: 'end' only fires once it is consumed.
  {
    const r = make([]);
    await tick();
    note('3:before-consumer');
    r.on('end', () => note('3:end'));
    note('3:listener-attached');
    r.resume();
    note('3:resumed');
    await tick();
  }

  // 4) no consumer at all: nothing is emitted.
  {
    const r = make(['q']);
    r.on('end', () => note('4:end-should-not-fire'));
    await tick();
    note('4:idle');
  }

  // 5) paused stream does not end until resumed.
  {
    const r = make(['p']);
    r.on('data', (c) => note('5:data:' + c));
    r.pause();
    r.on('end', () => note('5:end'));
    await tick();
    note('5:paused');
    r.resume();
    await tick();
  }

  console.log(log.join('\n'));
})();
