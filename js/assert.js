// Built-in node:assert implementation for KodKodJS

class AssertionError extends Error {
  constructor(options = {}) {
    const msg =
      options.message !== undefined
        ? String(options.message)
        : `Expected values to be strictly ${options.operator || 'equal'}`;
    super(msg);
    this.name = 'AssertionError';
    this.actual = options.actual;
    this.expected = options.expected;
    this.operator = options.operator || '==';
    this.generatedMessage = options.message === undefined;
  }
}

function getEnumerableSymbols(obj) {
  return Object.getOwnPropertySymbols(obj).filter((s) =>
    Object.prototype.propertyIsEnumerable.call(obj, s)
  );
}

function areBytesEqual(viewA, viewB) {
  if (viewA.byteLength !== viewB.byteLength) return false;
  const bytesA = new Uint8Array(viewA.buffer, viewA.byteOffset || 0, viewA.byteLength);
  const bytesB = new Uint8Array(viewB.buffer, viewB.byteOffset || 0, viewB.byteLength);
  for (let i = 0; i < bytesA.length; i++) {
    if (bytesA[i] !== bytesB[i]) return false;
  }
  return true;
}

function isDeepEqual(a, b, strict, memo = new Map()) {
  if (strict ? Object.is(a, b) : a === b) {
    return true;
  }

  if (a === null || b === null || typeof a !== 'object' || typeof b !== 'object') {
    if (typeof a === 'function' && typeof b === 'function') {
      return strict ? Object.is(a, b) : a === b;
    }
    return strict ? false : a == b;
  }

  if (strict && Object.getPrototypeOf(a) !== Object.getPrototypeOf(b)) {
    return false;
  }

  const tagA = Object.prototype.toString.call(a);
  const tagB = Object.prototype.toString.call(b);
  if (tagA !== tagB) {
    return false;
  }

  // Track active pair comparison to avoid infinite recursion on circular graphs.
  let seenForA = memo.get(a);
  if (seenForA && seenForA.has(b)) {
    return true;
  }
  if (!seenForA) {
    seenForA = new Set();
    memo.set(a, seenForA);
  }
  seenForA.add(b);

  try {
    if (a instanceof Date) {
      return strict
        ? Object.is(a.getTime(), b.getTime())
        : a.getTime() === b.getTime() || (Number.isNaN(a.getTime()) && Number.isNaN(b.getTime()));
    }

    if (a instanceof RegExp) {
      return a.source === b.source && a.flags === b.flags;
    }

    if (a instanceof Error) {
      if (a.message !== b.message || a.name !== b.name) {
        return false;
      }
    }

    if (a instanceof ArrayBuffer) {
      if (!areBytesEqual(a, b)) return false;
    } else if (ArrayBuffer.isView(a)) {
      if (strict && a.constructor !== b.constructor) return false;
      if (!areBytesEqual(a, b)) return false;
    }

    if (a instanceof Set) {
      if (a.size !== b.size) return false;
      const bItems = Array.from(b);
      const matched = new Array(bItems.length).fill(false);
      for (const itemA of a) {
        let found = false;
        for (let i = 0; i < bItems.length; i++) {
          if (!matched[i] && isDeepEqual(itemA, bItems[i], strict, memo)) {
            matched[i] = true;
            found = true;
            break;
          }
        }
        if (!found) return false;
      }
      return true;
    }

    if (a instanceof Map) {
      if (a.size !== b.size) return false;
      const bEntries = Array.from(b.entries());
      const matched = new Array(bEntries.length).fill(false);
      for (const [kA, vA] of a.entries()) {
        let found = false;
        for (let i = 0; i < bEntries.length; i++) {
          if (
            !matched[i] &&
            isDeepEqual(kA, bEntries[i][0], strict, memo) &&
            isDeepEqual(vA, bEntries[i][1], strict, memo)
          ) {
            matched[i] = true;
            found = true;
            break;
          }
        }
        if (!found) return false;
      }
      return true;
    }

    if (Array.isArray(a)) {
      if (!Array.isArray(b) || a.length !== b.length) return false;
    }

    const keysA = Object.keys(a);
    const keysB = Object.keys(b);
    if (keysA.length !== keysB.length) return false;
    for (const k of keysA) {
      if (!Object.prototype.hasOwnProperty.call(b, k)) return false;
      if (!isDeepEqual(a[k], b[k], strict, memo)) return false;
    }

    if (strict) {
      const symsA = getEnumerableSymbols(a);
      const symsB = getEnumerableSymbols(b);
      if (symsA.length !== symsB.length) return false;
      for (const s of symsA) {
        if (!Object.prototype.propertyIsEnumerable.call(b, s)) return false;
        if (!isDeepEqual(a[s], b[s], true, memo)) return false;
      }
    }

    return true;
  } finally {
    seenForA.delete(b);
  }
}

function formatThrownExpectation(err, expected) {
  if (expected === undefined) return true;
  if (expected instanceof RegExp) {
    return expected.test(String(err));
  }
  if (typeof expected === 'function') {
    if (expected === Error || Error.isPrototypeOf(expected)) {
      return err instanceof expected;
    }
    try {
      if (expected.prototype && err instanceof expected) {
        return true;
      }
    } catch (_) {}
    return expected(err) === true;
  }
  if (typeof expected === 'object' && expected !== null) {
    if (err === null || typeof err !== 'object') return false;
    for (const key of Object.keys(expected)) {
      const expVal = expected[key];
      const actVal = err[key];
      if (expVal instanceof RegExp) {
        if (!expVal.test(String(actVal))) return false;
      } else if (!isDeepEqual(actVal, expVal, true)) {
        return false;
      }
    }
    return true;
  }
  return false;
}

function assert(value, message) {
  if (!value) {
    throw new AssertionError({ message: message || 'Assertion failed', actual: value, expected: true, operator: '==' });
  }
}

assert.ok = assert;

assert.fail = function(actual, expected, message, operator = 'fail') {
  if (arguments.length <= 1) {
    const errArg = actual;
    if (errArg instanceof Error) throw errArg;
    throw new AssertionError({
      message: errArg !== undefined ? String(errArg) : 'Failed',
      operator: 'fail',
    });
  }
  throw new AssertionError({
    actual,
    expected,
    message: message !== undefined ? String(message) : 'Failed',
    operator,
  });
};

assert.equal = function(actual, expected, message) {
  if (actual != expected) {
    throw new AssertionError({ message: message || `${actual} == ${expected}`, actual, expected, operator: '==' });
  }
};

assert.notEqual = function(actual, expected, message) {
  if (actual == expected) {
    throw new AssertionError({ message: message || `${actual} != ${expected}`, actual, expected, operator: '!=' });
  }
};

assert.strictEqual = function(actual, expected, message) {
  if (!Object.is(actual, expected)) {
    throw new AssertionError({ message: message || `${actual} === ${expected}`, actual, expected, operator: '===' });
  }
};

assert.notStrictEqual = function(actual, expected, message) {
  if (Object.is(actual, expected)) {
    throw new AssertionError({ message: message || `${actual} !== ${expected}`, actual, expected, operator: '!==' });
  }
};

assert.deepStrictEqual = function(actual, expected, message) {
  if (!isDeepEqual(actual, expected, true)) {
    throw new AssertionError({
      message: message || 'Expected values to be strictly deep-equal',
      actual,
      expected,
      operator: 'deepStrictEqual',
    });
  }
};

assert.notDeepStrictEqual = function(actual, expected, message) {
  if (isDeepEqual(actual, expected, true)) {
    throw new AssertionError({
      message: message || 'Expected values not to be strictly deep-equal',
      actual,
      expected,
      operator: 'notDeepStrictEqual',
    });
  }
};

assert.deepEqual = function(actual, expected, message) {
  if (!isDeepEqual(actual, expected, false)) {
    throw new AssertionError({
      message: message || 'Expected values to be loosely deep-equal',
      actual,
      expected,
      operator: 'deepEqual',
    });
  }
};

assert.notDeepEqual = function(actual, expected, message) {
  if (isDeepEqual(actual, expected, false)) {
    throw new AssertionError({
      message: message || 'Expected values not to be loosely deep-equal',
      actual,
      expected,
      operator: 'notDeepEqual',
    });
  }
};

assert.match = function(string, regexp, message) {
  if (!(regexp instanceof RegExp)) {
    throw new TypeError('The "regexp" argument must be an instance of RegExp');
  }
  if (typeof string !== 'string' || !regexp.test(string)) {
    throw new AssertionError({
      message: message || `The input did not match the regular expression ${regexp}`,
      actual: string,
      expected: regexp,
      operator: 'match',
    });
  }
};

assert.doesNotMatch = function(string, regexp, message) {
  if (!(regexp instanceof RegExp)) {
    throw new TypeError('The "regexp" argument must be an instance of RegExp');
  }
  if (typeof string !== 'string' || regexp.test(string)) {
    throw new AssertionError({
      message: message || `The input was expected to not match the regular expression ${regexp}`,
      actual: string,
      expected: regexp,
      operator: 'doesNotMatch',
    });
  }
};

assert.throws = function(fn, error, message) {
  if (typeof fn !== 'function') {
    throw new TypeError('The "fn" argument must be of type function');
  }
  let expected = error;
  let customMessage = message;
  if (typeof error === 'string') {
    customMessage = error;
    expected = undefined;
  }
  let threw = false;
  let caught;
  try {
    fn();
  } catch (err) {
    threw = true;
    caught = err;
  }
  if (!threw) {
    throw new AssertionError({
      message: customMessage || 'Missing expected exception.',
      operator: 'throws',
    });
  }
  if (expected !== undefined && !formatThrownExpectation(caught, expected)) {
    throw new AssertionError({
      message: customMessage || `The error did not match expected criteria: ${caught}`,
      actual: caught,
      expected,
      operator: 'throws',
    });
  }
};

assert.doesNotThrow = function(fn, error, message) {
  if (typeof fn !== 'function') {
    throw new TypeError('The "fn" argument must be of type function');
  }
  let expected = error;
  let customMessage = message;
  if (typeof error === 'string') {
    customMessage = error;
    expected = undefined;
  }
  try {
    fn();
  } catch (err) {
    if (expected === undefined || formatThrownExpectation(err, expected)) {
      throw new AssertionError({
        message: customMessage || `Got unwanted exception: ${err && err.message ? err.message : err}`,
        actual: err,
        expected,
        operator: 'doesNotThrow',
      });
    }
    throw err;
  }
};

assert.rejects = async function(asyncFn, error, message) {
  let expected = error;
  let customMessage = message;
  if (typeof error === 'string') {
    customMessage = error;
    expected = undefined;
  }
  let promise;
  if (typeof asyncFn === 'function') {
    try {
      promise = Promise.resolve(asyncFn());
    } catch (syncErr) {
      if (expected !== undefined && !formatThrownExpectation(syncErr, expected)) {
        throw new AssertionError({
          message: customMessage || `The rejection did not match expected criteria: ${syncErr}`,
          actual: syncErr,
          expected,
          operator: 'rejects',
        });
      }
      return;
    }
  } else if (asyncFn && typeof asyncFn.then === 'function') {
    promise = asyncFn;
  } else {
    throw new TypeError('The "block" argument must be a function or Promise');
  }

  let rejected = false;
  let caught;
  try {
    await promise;
  } catch (err) {
    rejected = true;
    caught = err;
  }
  if (!rejected) {
    throw new AssertionError({
      message: customMessage || 'Missing expected rejection.',
      operator: 'rejects',
    });
  }
  if (expected !== undefined && !formatThrownExpectation(caught, expected)) {
    throw new AssertionError({
      message: customMessage || `The rejection did not match expected criteria: ${caught}`,
      actual: caught,
      expected,
      operator: 'rejects',
    });
  }
};

assert.doesNotReject = async function(asyncFn, error, message) {
  let expected = error;
  let customMessage = message;
  if (typeof error === 'string') {
    customMessage = error;
    expected = undefined;
  }
  const promise = typeof asyncFn === 'function' ? Promise.resolve(asyncFn()) : asyncFn;
  try {
    await promise;
  } catch (err) {
    if (expected === undefined || formatThrownExpectation(err, expected)) {
      throw new AssertionError({
        message: customMessage || `Got unwanted rejection: ${err && err.message ? err.message : err}`,
        actual: err,
        expected,
        operator: 'doesNotReject',
      });
    }
    throw err;
  }
};

assert.AssertionError = AssertionError;
assert.strict = Object.assign(function strictAssert(value, message) {
  assert(value, message);
}, assert, {
  equal: assert.strictEqual,
  notEqual: assert.notStrictEqual,
  deepEqual: assert.deepStrictEqual,
  notDeepEqual: assert.notDeepStrictEqual,
});

module.exports = assert;
