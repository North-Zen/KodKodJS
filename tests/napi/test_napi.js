const assert = require('node:assert');
const { execSync } = require('node:child_process');
const path = require('node:path');

const cFile = path.join(__dirname, 'addon.c');
const nodeFile = '/tmp/kod_test_addon.node';

// Compile addon.c into a shared library (.node)
execSync(`gcc -shared -fPIC -O2 "${cFile}" -o "${nodeFile}" -lpthread`, { stdio: 'inherit' });

const addon = require(nodeFile);

assert.strictEqual(addon.add(20, 22), 42);
assert.strictEqual(addon.greet('KodKodJS'), 'Hello, KodKodJS!');

const obj = { existing: true };
addon.mutateObj(obj);
assert.strictEqual(obj.mutatedByNapi, 99);
assert.strictEqual(obj.existing, true);

let threw = false;
try {
  addon.throwErr();
} catch (err) {
  threw = true;
  assert.strictEqual(err.message, 'Boom from C N-API addon');
  assert.strictEqual(err.code, 'ERR_NAPI_BOOM');
}
assert.strictEqual(threw, true);

// Test napi_call_function
const cbRes = addon.callCallback((x) => x * 2 + 1, 20);
assert.strictEqual(cbRes, 41);

// Test napi_create_buffer_copy + napi_get_buffer_info + napi_is_buffer
const inBuf = Buffer.from('hello kodkod');
const outBuf = addon.makeUpperBuffer(inBuf);
assert.strictEqual(Buffer.isBuffer(outBuf), true);
assert.strictEqual(outBuf.toString('utf8'), 'HELLO KODKOD');
assert.strictEqual(inBuf.toString('utf8'), 'hello kodkod');

// Test napi_create_async_work + napi_queue_async_work + napi_create_promise + napi_resolve_deferred
// + napi_create_threadsafe_function + napi_call_threadsafe_function + napi_release_threadsafe_function
(async () => {
  const asyncSum = await addon.asyncAdd(19, 23);
  assert.strictEqual(asyncSum, 42);

  const tsfnRes = await new Promise((resolve) => {
    addon.threadsafeTest(21, (val) => resolve(val));
  });
  assert.strictEqual(tsfnRes, 42);

  console.log('N-API addon tests passed!');
})();
