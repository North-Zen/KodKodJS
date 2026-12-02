const assert = require('node:assert/strict');
const cp = require('node:child_process');

async function main() {
  // 1. spawnSync large stdin -> stdout (>64 KiB pipe buffer) must not deadlock
  const bigInput = 'X'.repeat(160 * 1024);
  const resBig = cp.spawnSync('cat', [], { input: bigInput, encoding: 'utf8' });
  assert.equal(resBig.error || null, null);
  assert.equal(resBig.status, 0);
  assert.equal(resBig.stdout.length, bigInput.length);

  // 2. spawnSync timeout -> ETIMEDOUT
  const resTimeout = cp.spawnSync('sleep', ['2'], { timeout: 40 });
  assert.ok(resTimeout.error);
  assert.equal(resTimeout.error.code, 'ETIMEDOUT');

  // 3. spawnSync maxBuffer exceeded -> ENOBUFS
  const resMaxBuf = cp.spawnSync('sh', ['-c', 'yes a | head -c 4096'], { maxBuffer: 512 });
  assert.ok(resMaxBuf.error);
  assert.equal(resMaxBuf.error.code, 'ENOBUFS');

  // 4. Async spawn + kill via child handle reports signal cleanly
  const killResult = await new Promise((resolve) => {
    const child = cp.spawn('sleep', ['5']);
    assert.ok(child.pid > 0);
    child.on('close', (code, signal) => {
      resolve({ code, signal, killed: child.killed });
    });
    setTimeout(() => {
      child.kill('SIGTERM');
    }, 20);
  });
  assert.equal(killResult.killed, true);
  assert.equal(killResult.signal, 'SIGTERM');

  console.log('CHILD_PROCESS_COMPAT_OK');
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
