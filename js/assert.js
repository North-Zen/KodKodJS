// Built-in node:assert implementation for KodKodJS

class AssertionError extends Error {
  constructor(options = {}) {
    super(options.message || 'Assertion failed');
    this.name = 'AssertionError';
    this.actual = options.actual;
    this.expected = options.expected;
    this.operator = options.operator || '==';
  }
}

function assert(value, message) {
  if (!value) {
    throw new AssertionError({ message: message || 'Assertion failed', actual: value, expected: true });
  }
}

assert.ok = assert;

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
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new AssertionError({ message: message || 'Deep strict equality failed', actual, expected, operator: 'deepStrictEqual' });
  }
};

assert.deepEqual = assert.deepStrictEqual;

assert.throws = function(fn, expected, message) {
  let threw = false;
  let caught = null;
  try {
    fn();
  } catch (err) {
    threw = true;
    caught = err;
  }
  if (!threw) {
    throw new AssertionError({ message: message || 'Missing expected exception', operator: 'throws' });
  }
};

assert.doesNotThrow = function(fn, message) {
  try {
    fn();
  } catch (err) {
    throw new AssertionError({ message: message || `Got unexpected exception: ${err.message}`, operator: 'doesNotThrow' });
  }
};

assert.AssertionError = AssertionError;

module.exports = assert;
