const assert = require('node:assert/strict');
const cp = require('node:child_process');
const timersPromises = require('node:timers/promises');

async function main() {
  // 1. setInterval repeats reliably with arguments and stops on clearInterval
  const intervalValues = await new Promise((resolve) => {
    const seen = [];
    const handle = setInterval((prefix, factor) => {
      seen.push(`${prefix}:${seen.length * factor}`);
      if (seen.length === 4) {
        clearInterval(handle);
        resolve(seen);
      }
    }, 5, 'tick', 2);
    assert.equal(handle.hasRef(), true);
  });
  assert.deepEqual(intervalValues, ['tick:0', 'tick:2', 'tick:4', 'tick:6']);

  // 2. Clearing a ready timer from an earlier timer prevents execution
  const siblingFired = await new Promise((resolve) => {
    let secondCalled = false;
    let t2;
    setTimeout(() => {
      clearTimeout(t2);
      setTimeout(() => resolve(secondCalled), 10);
    }, 0);
    t2 = setTimeout(() => {
      secondCalled = true;
    }, 0);
  });
  assert.equal(siblingFired, false);

  // 3. nextTick runs before Promise microtasks, both before macrotask timers
  const order = [];
  await new Promise((resolve) => {
    setTimeout(() => {
      order.push('timeout');
      resolve();
    }, 0);
    Promise.resolve().then(() => order.push('promise'));
    queueMicrotask(() => order.push('microtask'));
    process.nextTick(() => order.push('nextTick'));
  });
  assert.equal(order[0], 'nextTick');
  assert.equal(order[order.length - 1], 'timeout');
  assert.ok(order.includes('promise'));
  assert.ok(order.includes('microtask'));

  // 4. unref()'d timer still fires while other ref'd work keeps loop alive
  const unrefFired = await new Promise((resolve) => {
    let fired = false;
    const t = setTimeout(() => {
      fired = true;
    }, 5);
    assert.equal(t.hasRef(), true);
    assert.equal(t.unref(), t);
    assert.equal(t.hasRef(), false);
    setTimeout(() => resolve(fired), 25);
  });
  assert.equal(unrefFired, true);

  // 5. Standalone unref()'d interval does not keep process alive
  const unrefExit = await new Promise((resolve) => {
    const child = cp.spawn(
      process.execPath,
      [
        '-e',
        [
          "const h = setInterval(() => console.log('SHOULD_NOT_RUN'), 5000);",
          'h.unref();',
          "if (h.hasRef() !== false) throw new Error('expected hasRef false');",
          "console.log('UNREF_EXIT_OK');",
        ].join(' '),
      ],
      { stdio: ['ignore', 'pipe', 'pipe'] }
    );
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', (d) => {
      stdout += String(d);
    });
    child.stderr.on('data', (d) => {
      stderr += String(d);
    });
    child.on('close', (code) => resolve({ code, stdout, stderr }));
  });
  assert.equal(unrefExit.code, 0);
  assert.equal(unrefExit.stderr, '');
  assert.equal(unrefExit.stdout.trim(), 'UNREF_EXIT_OK');

  // 6. timers/promises
  const tpVal = await timersPromises.setTimeout(5, 'tp_ok');
  assert.equal(tpVal, 'tp_ok');

  console.log('TIMERS_COMPAT_OK');
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
