import assert from 'node:assert';
import path, { join } from 'node:path';
import mathDefault, { add, multiply } from './math.mjs';
import legacyDefault, { greeting, double } from './legacy.cjs';

console.log('=== KodKodJS ES Modules Test ===');

// 1. Static ESM imports (named + default)
assert.strictEqual(add(2, 3), 5);
assert.strictEqual(multiply(4, 5), 20);
assert.strictEqual(mathDefault.name, 'math-esm');
console.log('1. Static ESM imports: PASS');

// 2. Builtin node:* default + named imports
assert.strictEqual(join('a', 'b', 'c'), path.join('a', 'b', 'c'));
console.log('2. Builtin node:path interop: PASS');

// 3. CJS interop (default + named)
assert.strictEqual(greeting, 'Hello from CJS!');
assert.strictEqual(double(21), 42);
assert.strictEqual(legacyDefault.greeting, 'Hello from CJS!');
console.log('3. CJS interop (.cjs -> .mjs): PASS');

// 4. import.meta.url
assert.ok(typeof import.meta.url === 'string' && import.meta.url.startsWith('file://'));
assert.ok(import.meta.url.endsWith('/tests/integration/esm_test/main.mjs'));
console.log('4. import.meta.url:', import.meta.url);

// 5. Dynamic import()
const dyn = await import('./dynamic.mjs');
assert.strictEqual(dyn.dynamicMessage, 'loaded dynamically!');
assert.strictEqual(dyn.default('KodKodJS'), 'Hello, KodKodJS!');
assert.ok(dyn.metaUrl.endsWith('/tests/integration/esm_test/dynamic.mjs'));
console.log('5. Dynamic import(): PASS');

// 6. Top-level await + setTimeout
const tlaResult = await new Promise((resolve) => {
  setTimeout(() => resolve('tla-ok'), 15);
});
assert.strictEqual(tlaResult, 'tla-ok');
console.log('6. Top-level await + setTimeout: PASS');

setTimeout(() => {
  console.log('7. Post-TLA event loop timer: PASS');
  console.log('>>> ALL ESM TESTS PASSED! <<<');
}, 10);
