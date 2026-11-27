const assert = require('node:assert');
const { execSync } = require('node:child_process');
const path = require('node:path');

const cFile = path.join(__dirname, 'addon.c');
const nodeFile = '/tmp/kod_test_addon.node';

// Compile addon.c into a shared library (.node)
execSync(`gcc -shared -fPIC -O2 "${cFile}" -o "${nodeFile}"`, { stdio: 'inherit' });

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

console.log('N-API addon tests passed!');
