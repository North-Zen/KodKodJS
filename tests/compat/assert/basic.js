const assert = require('node:assert');

function expectPass(name, fn) {
  try {
    fn();
    console.log('PASS:' + name);
  } catch (err) {
    console.log('FAIL:' + name + ':' + err.message);
  }
}

function expectFail(name, fn) {
  try {
    fn();
    console.log('UNEXPECTED_PASS:' + name);
  } catch (err) {
    console.log('FAIL_AS_EXPECTED:' + name + ':' + (err.name || 'Error'));
  }
}

async function main() {
  // 1. Key order invariance in deepStrictEqual
  expectPass('key_order', () => assert.deepStrictEqual({ a: 1, b: 2 }, { b: 2, a: 1 }));

  // 2. NaN and -0 vs +0
  expectPass('nan', () => assert.deepStrictEqual({ v: NaN }, { v: NaN }));
  expectFail('neg_zero', () => assert.deepStrictEqual(-0, +0));

  // 3. undefined property presence
  expectFail('undef_prop', () => assert.deepStrictEqual({ a: undefined }, {}));
  expectPass('undef_same', () => assert.deepStrictEqual({ a: undefined }, { a: undefined }));

  // 4. Prototypes
  class Foo { constructor(x) { this.x = x; } }
  class Bar { constructor(x) { this.x = x; } }
  expectFail('proto_diff', () => assert.deepStrictEqual(new Foo(1), new Bar(1)));
  expectPass('proto_same', () => assert.deepStrictEqual(new Foo(1), new Foo(1)));
  expectFail('proto_null', () => assert.deepStrictEqual(Object.create(null), {}));

  // 5. Map & Set
  expectPass('map_eq', () => assert.deepStrictEqual(new Map([['a', 1], ['b', { c: 2 }]]), new Map([['b', { c: 2 }], ['a', 1]])));
  expectFail('map_neq', () => assert.deepStrictEqual(new Map([['a', 1]]), new Map([['a', '1']])));
  expectPass('set_eq', () => assert.deepStrictEqual(new Set([1, 2, { x: 3 }]), new Set([{ x: 3 }, 2, 1])));
  expectFail('set_neq', () => assert.deepStrictEqual(new Set([1, 2]), new Set([1, 3])));

  // 6. RegExp, Date, TypedArray
  expectPass('date_eq', () => assert.deepStrictEqual(new Date(1000), new Date(1000)));
  expectFail('date_neq', () => assert.deepStrictEqual(new Date(1000), new Date(2000)));
  expectPass('regex_eq', () => assert.deepStrictEqual(/abc/gi, /abc/ig));
  expectFail('regex_neq', () => assert.deepStrictEqual(/abc/g, /abc/i));
  expectFail('ta_vs_buf', () => assert.deepStrictEqual(Buffer.from([1, 2]), new Uint8Array([1, 2])));

  // 7. Circular objects
  const c1 = { name: 'loop' }; c1.self = c1;
  const c2 = { name: 'loop' }; c2.self = c2;
  expectPass('circular', () => assert.deepStrictEqual(c1, c2));

  // 8. Loose deepEqual vs deepStrictEqual
  expectPass('loose_deepEqual', () => assert.deepEqual({ a: 1, b: [2] }, { b: ['2'], a: '1' }));
  expectFail('strict_deepStrictEqual_num_str', () => assert.deepStrictEqual({ a: 1 }, { a: '1' }));

  // 9. throws with expected (RegExp, Class, Predicate, Object)
  expectPass('throws_regex', () => assert.throws(() => { throw new TypeError('bad input 42'); }, /input \d+/));
  expectFail('throws_regex_mismatch', () => assert.throws(() => { throw new TypeError('other'); }, /input \d+/));
  expectPass('throws_class', () => assert.throws(() => { throw new TypeError('bad'); }, TypeError));
  expectFail('throws_class_mismatch', () => assert.throws(() => { throw new Error('bad'); }, TypeError));
  expectPass('throws_obj', () => assert.throws(() => { const e = new Error('oops'); e.code = 'E_FOO'; throw e; }, { name: 'Error', code: 'E_FOO' }));
  expectPass('throws_pred', () => assert.throws(() => { throw new RangeError('out'); }, (e) => e instanceof RangeError));

  // 10. match / doesNotMatch / fail
  expectPass('match_ok', () => assert.match('hello kod', /kod$/));
  expectFail('match_fail', () => assert.match('hello kod', /node/));
  expectPass('doesNotMatch_ok', () => assert.doesNotMatch('hello kod', /node/));
  expectFail('fail_fn', () => assert.fail('forced failure'));

  // 11. rejects / doesNotReject
  await assert.rejects(async () => { throw new TypeError('async boom'); }, /boom/);
  console.log('PASS:rejects_async_fn');
  await assert.rejects(Promise.reject(new RangeError('p boom')), RangeError);
  console.log('PASS:rejects_promise');
  let rejMismatch = false;
  try {
    await assert.rejects(Promise.resolve('ok'));
  } catch (e) {
    rejMismatch = e.name === 'AssertionError';
  }
  console.log('REJ_MISMATCH:' + rejMismatch);
  await assert.doesNotReject(async () => 123);
  console.log('PASS:doesNotReject');
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
