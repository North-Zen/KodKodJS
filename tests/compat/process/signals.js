const assert = require('node:assert/strict');
const cp = require('node:child_process');

async function runChild(script) {
  return await new Promise((resolve) => {
    const child = cp.spawn(process.execPath, ['-e', script], {
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let stdout = '';
    let stderr = '';
    child.stdout.on('data', (chunk) => {
      stdout += String(chunk);
    });
    child.stderr.on('data', (chunk) => {
      stderr += String(chunk);
    });
    child.on('close', (code, signal) => {
      resolve({ code, signal, stdout, stderr, pid: child.pid });
    });
  });
}

async function main() {
  // 1. process.kill self-check and error codes
  assert.equal(process.kill(process.pid, 0), true);

  assert.throws(
    () => process.kill(99999999, 0),
    (err) => err instanceof Error && err.code === 'ESRCH'
  );

  assert.throws(
    () => process.kill(process.pid, 'SIGBOGUS'),
    (err) => err instanceof TypeError && err.code === 'ERR_UNKNOWN_SIGNAL'
  );

  assert.throws(
    () => process.kill('bad', 0),
    (err) => err instanceof TypeError && err.code === 'ERR_INVALID_ARG_TYPE'
  );

  // 2. Signal listener alone does not hang the event loop
  const idleExit = await runChild(
    "process.on('SIGTERM', () => {}); console.log('IDLE_OK');"
  );
  assert.equal(idleExit.code, 0);
  assert.equal(idleExit.signal, null);
  assert.equal(idleExit.stdout.trim(), 'IDLE_OK');

  // 3. process.once('SIGTERM', (name, code) => ...) receives external SIGTERM and exits 0
  const sigtermRes = await new Promise((resolve) => {
    const child = cp.spawn(
      process.execPath,
      [
        '-e',
        [
          "const t = setInterval(() => {}, 1000);",
          "process.once('SIGTERM', (name, code) => {",
          "  console.log('GOT:' + name + ':' + code);",
          "  clearInterval(t);",
          "});",
          "console.log('READY');",
        ].join(' '),
      ],
      { stdio: ['ignore', 'pipe', 'pipe'] }
    );
    let stdout = '';
    let stderr = '';
    let sent = false;
    child.stdout.on('data', (chunk) => {
      stdout += String(chunk);
      if (!sent && stdout.includes('READY')) {
        sent = true;
        child.kill('SIGTERM');
      }
    });
    child.stderr.on('data', (chunk) => {
      stderr += String(chunk);
    });
    child.on('close', (code, signal) => {
      resolve({ code, signal, stdout, stderr });
    });
  });
  assert.equal(sigtermRes.stderr, '');
  assert.equal(sigtermRes.code, 0);
  assert.equal(sigtermRes.signal, null);
  assert.ok(sigtermRes.stdout.includes('GOT:SIGTERM:15'));

  // 4. process.off restores default OS termination when listener is removed
  const offRes = await new Promise((resolve) => {
    const child = cp.spawn(
      process.execPath,
      [
        '-e',
        [
          "const t = setInterval(() => {}, 1000);",
          "const fn = () => { clearInterval(t); };",
          "process.on('SIGTERM', fn);",
          "process.off('SIGTERM', fn);",
          "console.log('READY');",
        ].join(' '),
      ],
      { stdio: ['ignore', 'pipe', 'pipe'] }
    );
    let stdout = '';
    let sent = false;
    child.stdout.on('data', (chunk) => {
      stdout += String(chunk);
      if (!sent && stdout.includes('READY')) {
        sent = true;
        child.kill('SIGTERM');
      }
    });
    child.on('close', (code, signal) => {
      resolve({ code, signal, stdout });
    });
  });
  assert.equal(offRes.signal, 'SIGTERM');

  // 4b. process.removeAllListeners() also restores default OS termination
  const removeAllRes = await new Promise((resolve) => {
    const child = cp.spawn(
      process.execPath,
      [
        '-e',
        [
          "const t = setInterval(() => {}, 1000);",
          "process.on('SIGTERM', () => { clearInterval(t); });",
          "process.removeAllListeners();",
          "console.log('READY');",
        ].join(' '),
      ],
      { stdio: ['ignore', 'pipe', 'pipe'] }
    );
    let stdout = '';
    let sent = false;
    child.stdout.on('data', (chunk) => {
      stdout += String(chunk);
      if (!sent && stdout.includes('READY')) {
        sent = true;
        child.kill('SIGTERM');
      }
    });
    child.on('close', (code, signal) => {
      resolve({ code, signal, stdout });
    });
  });
  assert.equal(removeAllRes.signal, 'SIGTERM');

  // 5. Self-signaling SIGINT via process.kill(process.pid, 'SIGINT')
  const selfIntRes = await runChild(
    [
      "const t = setInterval(() => {}, 1000);",
      "process.once('SIGINT', (name, code) => {",
      "  console.log('SELF:' + name + ':' + code);",
      "  clearInterval(t);",
      "});",
      "setTimeout(() => process.kill(process.pid, 'SIGINT'), 10);",
    ].join(' ')
  );
  assert.equal(selfIntRes.stderr, '');
  assert.equal(selfIntRes.code, 0);
  assert.ok(selfIntRes.stdout.includes('SELF:SIGINT:2'));

  console.log('PROCESS_SIGNALS_COMPAT_OK');
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
