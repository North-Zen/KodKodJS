const assert = require('node:assert');
const {
  spawnSync,
  execSync,
  execFileSync,
  spawn,
  exec,
  execFile,
  ChildProcess,
} = require('node:child_process');
const {
  AsyncLocalStorage,
  AsyncResource,
  executionAsyncId,
  triggerAsyncId,
} = require('node:async_hooks');

async function testChildProcess() {
  console.log('1. Testing execSync / spawnSync / execFileSync...');
  const out = execSync('echo hello-kodkod', { encoding: 'utf8' }).trim();
  assert.strictEqual(out, 'hello-kodkod');

  const bufOut = execSync('echo buffer-out');
  assert.ok(Buffer.isBuffer(bufOut));
  assert.strictEqual(bufOut.toString('utf8').trim(), 'buffer-out');

  const syncRes = spawnSync('cat', [], { input: 'stdin-roundtrip', encoding: 'utf8' });
  assert.strictEqual(syncRes.status, 0);
  assert.strictEqual(syncRes.stdout, 'stdin-roundtrip');
  assert.ok(syncRes.pid > 0);

  const fileOut = execFileSync('echo', ['arg1', 'arg2'], { encoding: 'utf8' }).trim();
  assert.strictEqual(fileOut, 'arg1 arg2');

  console.log('2. Testing async spawn (stdout, stderr, stdin, exit, close)...');
  await new Promise((resolve, reject) => {
    const child = spawn('sh', ['-c', 'read line; echo "OUT:$line"; echo "ERR:$line" >&2; exit 42']);
    assert.ok(child instanceof ChildProcess);
    assert.ok(child.pid > 0);

    let stdoutData = '';
    let stderrData = '';
    let exitCode = null;

    child.stdout.on('data', (chunk) => {
      stdoutData += chunk.toString('utf8');
    });
    child.stderr.on('data', (chunk) => {
      stderrData += chunk.toString('utf8');
    });
    child.on('exit', (code) => {
      exitCode = code;
    });
    child.on('close', (code) => {
      try {
        assert.strictEqual(stdoutData.trim(), 'OUT:ping');
        assert.strictEqual(stderrData.trim(), 'ERR:ping');
        assert.strictEqual(exitCode, 42);
        assert.strictEqual(code, 42);
        resolve();
      } catch (e) {
        reject(e);
      }
    });

    child.stdin.write('ping\n');
    child.stdin.end();
  });

  console.log('3. Testing async exec & execFile...');
  await new Promise((resolve, reject) => {
    exec('echo async-exec-ok', (err, stdout, stderr) => {
      if (err) return reject(err);
      assert.strictEqual(stdout.trim(), 'async-exec-ok');
      assert.strictEqual(stderr, '');
      resolve();
    });
  });

  await new Promise((resolve, reject) => {
    execFile('echo', ['async-file-ok'], (err, stdout) => {
      if (err) return reject(err);
      assert.strictEqual(stdout.trim(), 'async-file-ok');
      resolve();
    });
  });

  console.log('4. Testing child.kill()...');
  await new Promise((resolve, reject) => {
    const sleeper = spawn('sleep', ['10']);
    sleeper.on('close', (code, signal) => {
      try {
        assert.strictEqual(sleeper.killed, true);
        assert.ok(signal === 'SIGTERM' || code !== 0);
        resolve();
      } catch (e) {
        reject(e);
      }
    });
    setTimeout(() => sleeper.kill('SIGTERM'), 30);
  });
}

async function testAsyncHooks() {
  console.log('5. Testing AsyncLocalStorage (run, getStore, enterWith, exit, disable)...');
  const als = new AsyncLocalStorage();
  assert.strictEqual(als.getStore(), undefined);

  als.run({ reqId: 'r1' }, () => {
    assert.deepStrictEqual(als.getStore(), { reqId: 'r1' });
    als.run({ reqId: 'r2' }, () => {
      assert.deepStrictEqual(als.getStore(), { reqId: 'r2' });
    });
    assert.deepStrictEqual(als.getStore(), { reqId: 'r1' });
    als.exit(() => {
      assert.strictEqual(als.getStore(), undefined);
    });
    assert.deepStrictEqual(als.getStore(), { reqId: 'r1' });
  });
  assert.strictEqual(als.getStore(), undefined);

  console.log('6. Testing AsyncLocalStorage across setTimeout, setImmediate, nextTick, queueMicrotask...');
  await new Promise((resolve, reject) => {
    let checks = 0;
    const done = () => {
      checks++;
      if (checks === 4) resolve();
    };

    als.run('ctx-timers', () => {
      setTimeout(() => {
        try {
          assert.strictEqual(als.getStore(), 'ctx-timers');
          done();
        } catch (e) { reject(e); }
      }, 10);

      setImmediate(() => {
        try {
          assert.strictEqual(als.getStore(), 'ctx-timers');
          done();
        } catch (e) { reject(e); }
      });

      process.nextTick(() => {
        try {
          assert.strictEqual(als.getStore(), 'ctx-timers');
          done();
        } catch (e) { reject(e); }
      });

      queueMicrotask(() => {
        try {
          assert.strictEqual(als.getStore(), 'ctx-timers');
          done();
        } catch (e) { reject(e); }
      });
    });
  });

  console.log('7. Testing AsyncLocalStorage across Promise.then & concurrent async/await...');
  const p1 = als.run({ user: 'alice' }, async () => {
    assert.strictEqual(als.getStore().user, 'alice');
    await new Promise((r) => queueMicrotask(r));
    assert.strictEqual(als.getStore().user, 'alice');
    await new Promise((r) => setTimeout(r, 15));
    assert.strictEqual(als.getStore().user, 'alice');
    return als.getStore().user;
  });

  const p2 = als.run({ user: 'bob' }, async () => {
    assert.strictEqual(als.getStore().user, 'bob');
    await new Promise((r) => setTimeout(r, 5));
    assert.strictEqual(als.getStore().user, 'bob');
    return Promise.resolve().then(() => als.getStore().user);
  });

  const [u1, u2] = await Promise.all([p1, p2]);
  assert.strictEqual(u1, 'alice');
  assert.strictEqual(u2, 'bob');
  assert.strictEqual(als.getStore(), undefined);

  console.log('8. Testing AsyncResource & executionAsyncId/triggerAsyncId...');
  assert.strictEqual(typeof executionAsyncId(), 'number');
  assert.strictEqual(typeof triggerAsyncId(), 'number');

  const res = als.run('res-ctx', () => new AsyncResource('CustomTask'));
  assert.ok(res.asyncId() > 1);
  const boundFn = res.bind((x) => {
    assert.strictEqual(als.getStore(), 'res-ctx');
    assert.strictEqual(executionAsyncId(), res.asyncId());
    return x * 2;
  });
  assert.strictEqual(boundFn(21), 42);
  assert.strictEqual(als.getStore(), undefined);
}

(async () => {
  await testChildProcess();
  await testAsyncHooks();
  console.log('\n>>> ALL child_process & async_hooks TESTS PASSED! <<<');
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
