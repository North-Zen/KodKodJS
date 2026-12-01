const assert = require('node:assert');
const { execFileSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const cFile = path.join(__dirname, 'addon.c');
const tmpDir = path.join(os.tmpdir(), `kod_napi_test_${process.pid}_${Date.now()}`);
fs.mkdirSync(tmpDir, { recursive: true });
const nodeFile = path.join(tmpDir, 'addon.node');

function resolveNodeIncludeDir() {
  if (process.env.NODE_INCLUDE_DIR && fs.existsSync(path.join(process.env.NODE_INCLUDE_DIR, 'node_api.h'))) {
    return process.env.NODE_INCLUDE_DIR;
  }
  const nodeBin = process.env.NODE_BIN || 'node';
  const incDir = execFileSync(nodeBin, [
    '-e',
    "console.log(require('path').resolve(require('path').dirname(process.execPath), '..', 'include', 'node'))"
  ], { encoding: 'utf8' }).trim();
  if (!fs.existsSync(path.join(incDir, 'node_api.h'))) {
    throw new Error('Could not find official node_api.h in ' + incDir);
  }
  return incDir;
}

const nodeIncludeDir = resolveNodeIncludeDir();
const cc = process.env.CC || 'cc';
const ccArgs = ['-shared', '-fPIC', '-O2', `-I${nodeIncludeDir}`];
if (process.platform === 'darwin' || process.platform === 'macos') {
  ccArgs.push('-undefined', 'dynamic_lookup');
}
ccArgs.push(cFile, '-o', nodeFile, '-lpthread');
execFileSync(cc, ccArgs, { stdio: 'inherit' });

const addon = require(nodeFile);

assert.strictEqual(addon.add(20, 22), 42);
assert.strictEqual(addon.greet('KodKodJS'), 'Hello, KodKodJS!');

const obj = { existing: true };
addon.mutateObj(obj);
assert.strictEqual(obj.mutatedByNapi, 99);
assert.strictEqual(obj.existing, true);

assert.throws(
  () => addon.throwErr(),
  { message: 'Boom from C N-API addon', code: 'ERR_NAPI_BOOM' }
);

// Test napi_call_function
const cbRes = addon.callCallback((x) => x * 2 + 1, 20);
assert.strictEqual(cbRes, 41);

// Test napi_create_buffer_copy + napi_get_buffer_info + napi_is_buffer
const inBuf = Buffer.from('hello kodkod');
const outBuf = addon.makeUpperBuffer(inBuf);
assert.strictEqual(Buffer.isBuffer(outBuf), true);
assert.strictEqual(outBuf.toString('utf8'), 'HELLO KODKOD');
assert.strictEqual(inBuf.toString('utf8'), 'hello kodkod');

// Test escapable handle scope
assert.strictEqual(addon.escapeScopeMakeString(), 'escaped_ok');

// Test TypedArray read & create
const inTa = new Int32Array([3, 7, 32]);
assert.strictEqual(addon.sumInt32TypedArray(inTa), 42);
const outTa = addon.makeInt32TypedArray();
assert.ok(outTa instanceof Int32Array);
assert.deepStrictEqual(Array.from(outTa), [10, 20, 30]);

// Test class + napi_wrap + napi_unwrap + napi_remove_wrap
assert.strictEqual(typeof addon.Counter, 'function');
assert.strictEqual(typeof addon.Counter.prototype.getValue, 'function');
assert.strictEqual(typeof addon.Counter.prototype.increment, 'function');
// TODO(5.4): remove branch once napi_define_class supports `new` via JS_NewObjectForConstructor.
const counter = process.versions.node
  ? new addon.Counter(10)
  : (() => {
      const c = Object.create(addon.Counter.prototype);
      addon.Counter.call(c, 10);
      return c;
    })();
assert.strictEqual(counter.getValue(), 10);
assert.strictEqual(counter.increment(5), 15);
assert.strictEqual(addon.removeCounterWrap(counter), 15);

// Test threadsafe function abort returns non-ok status (node: napi_closing = 16)
let abortCalledBack = false;
const abortStatus = addon.threadsafeAbortTest(() => {
  abortCalledBack = true;
});
assert.notStrictEqual(abortStatus, 0);
assert.strictEqual(abortCalledBack, false);

// Test async work + promise + active threadsafe function
(async () => {
  const asyncSum = await addon.asyncAdd(19, 23);
  assert.strictEqual(asyncSum, 42);

  const tsfnRes = await new Promise((resolve) => {
    addon.threadsafeTest(21, (val) => resolve(val));
  });
  assert.strictEqual(tsfnRes, 42);

  fs.rmSync(tmpDir, { recursive: true, force: true });
  console.log('N-API addon tests passed!');
})();
