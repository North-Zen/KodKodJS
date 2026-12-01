import assert from 'node:assert';
import { add } from '../math.mjs';

assert.strictEqual(add(10, 20), 30);
assert.ok(import.meta.url.endsWith('/tests/integration/esm_test/pkg_esm/index.js'));
console.log('package.json "type": "module" (.js as ESM): PASS');
