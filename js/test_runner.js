// KodKodJS built-in test runner (`kod:test`, `bun:test`, `node:test`)
(function () {
  function isPlainObject(val) {
    if (typeof val !== 'object' || val === null) return false;
    const proto = Object.getPrototypeOf(val);
    return proto === null || proto === Object.prototype;
  }

  function deepEqual(a, b, strict) {
    if (Object.is(a, b)) return true;
    if (a === null || b === null || typeof a !== 'object' || typeof b !== 'object') {
      return false;
    }
    if (strict && Object.getPrototypeOf(a) !== Object.getPrototypeOf(b)) {
      return false;
    }
    if (a instanceof Date && b instanceof Date) {
      return Object.is(a.getTime(), b.getTime());
    }
    if (a instanceof RegExp && b instanceof RegExp) {
      return a.source === b.source && a.flags === b.flags;
    }
    if (a instanceof Map && b instanceof Map) {
      if (a.size !== b.size) return false;
      for (const [k, v] of a.entries()) {
        if (!b.has(k) || !deepEqual(v, b.get(k), strict)) return false;
      }
      return true;
    }
    if (a instanceof Set && b instanceof Set) {
      if (a.size !== b.size) return false;
      for (const v of a.values()) {
        if (!b.has(v)) return false;
      }
      return true;
    }
    if (Array.isArray(a) || Array.isArray(b)) {
      if (!Array.isArray(a) || !Array.isArray(b) || a.length !== b.length) return false;
      for (let i = 0; i < a.length; i++) {
        if (strict && !(i in a) !== !(i in b)) return false;
        if (!deepEqual(a[i], b[i], strict)) return false;
      }
      return true;
    }

    const keysA = Object.keys(a);
    const keysB = Object.keys(b);
    const filteredA = strict ? keysA : keysA.filter((k) => a[k] !== undefined);
    const filteredB = strict ? keysB : keysB.filter((k) => b[k] !== undefined);
    if (filteredA.length !== filteredB.length) return false;

    for (const key of filteredA) {
      if (!Object.prototype.hasOwnProperty.call(b, key)) return false;
      if (!deepEqual(a[key], b[key], strict)) return false;
    }
    return true;
  }

  function formatValue(val) {
    if (val === undefined) return 'undefined';
    if (val === null) return 'null';
    if (typeof val === 'string') return JSON.stringify(val);
    if (typeof val === 'function') return `[Function ${val.name || 'anonymous'}]`;
    if (val instanceof RegExp) return val.toString();
    if (val instanceof Error) return `${val.name}: ${val.message}`;
    try {
      return JSON.stringify(val);
    } catch (_) {
      return String(val);
    }
  }

  function assertCondition(pass, negate, message, negatedMessage) {
    const ok = negate ? !pass : pass;
    if (!ok) {
      throw new Error(negate ? negatedMessage : message);
    }
  }

  function createMatchers(actual, negate) {
    const matchers = {
      toBe(expected) {
        assertCondition(
          Object.is(actual, expected),
          negate,
          `Expected ${formatValue(actual)} to be ${formatValue(expected)}`,
          `Expected ${formatValue(actual)} not to be ${formatValue(expected)}`
        );
      },
      toEqual(expected) {
        assertCondition(
          deepEqual(actual, expected, false),
          negate,
          `Expected ${formatValue(actual)} to equal ${formatValue(expected)}`,
          `Expected ${formatValue(actual)} not to equal ${formatValue(expected)}`
        );
      },
      toStrictEqual(expected) {
        assertCondition(
          deepEqual(actual, expected, true),
          negate,
          `Expected ${formatValue(actual)} to strictly equal ${formatValue(expected)}`,
          `Expected ${formatValue(actual)} not to strictly equal ${formatValue(expected)}`
        );
      },
      toBeTruthy() {
        assertCondition(
          Boolean(actual),
          negate,
          `Expected ${formatValue(actual)} to be truthy`,
          `Expected ${formatValue(actual)} not to be truthy`
        );
      },
      toBeFalsy() {
        assertCondition(
          !actual,
          negate,
          `Expected ${formatValue(actual)} to be falsy`,
          `Expected ${formatValue(actual)} not to be falsy`
        );
      },
      toBeNull() {
        assertCondition(
          actual === null,
          negate,
          `Expected ${formatValue(actual)} to be null`,
          `Expected ${formatValue(actual)} not to be null`
        );
      },
      toBeUndefined() {
        assertCondition(
          actual === undefined,
          negate,
          `Expected ${formatValue(actual)} to be undefined`,
          `Expected ${formatValue(actual)} not to be undefined`
        );
      },
      toBeDefined() {
        assertCondition(
          actual !== undefined,
          negate,
          `Expected value to be defined`,
          `Expected ${formatValue(actual)} to be undefined`
        );
      },
      toBeNaN() {
        assertCondition(
          Number.isNaN(actual),
          negate,
          `Expected ${formatValue(actual)} to be NaN`,
          `Expected ${formatValue(actual)} not to be NaN`
        );
      },
      toBeGreaterThan(expected) {
        assertCondition(
          actual > expected,
          negate,
          `Expected ${formatValue(actual)} > ${formatValue(expected)}`,
          `Expected ${formatValue(actual)} <= ${formatValue(expected)}`
        );
      },
      toBeGreaterThanOrEqual(expected) {
        assertCondition(
          actual >= expected,
          negate,
          `Expected ${formatValue(actual)} >= ${formatValue(expected)}`,
          `Expected ${formatValue(actual)} < ${formatValue(expected)}`
        );
      },
      toBeLessThan(expected) {
        assertCondition(
          actual < expected,
          negate,
          `Expected ${formatValue(actual)} < ${formatValue(expected)}`,
          `Expected ${formatValue(actual)} >= ${formatValue(expected)}`
        );
      },
      toBeLessThanOrEqual(expected) {
        assertCondition(
          actual <= expected,
          negate,
          `Expected ${formatValue(actual)} <= ${formatValue(expected)}`,
          `Expected ${formatValue(actual)} > ${formatValue(expected)}`
        );
      },
      toBeCloseTo(expected, numDigits = 2) {
        const diff = Math.abs(actual - expected);
        const pass = diff < Math.pow(10, -numDigits) / 2;
        assertCondition(
          pass,
          negate,
          `Expected ${formatValue(actual)} to be close to ${formatValue(expected)}`,
          `Expected ${formatValue(actual)} not to be close to ${formatValue(expected)}`
        );
      },
      toContain(item) {
        let pass = false;
        if (typeof actual === 'string') {
          pass = actual.includes(String(item));
        } else if (Array.isArray(actual)) {
          pass = actual.some((el) => Object.is(el, item) || deepEqual(el, item, false));
        } else if (actual && typeof actual[Symbol.iterator] === 'function') {
          for (const el of actual) {
            if (Object.is(el, item) || deepEqual(el, item, false)) {
              pass = true;
              break;
            }
          }
        }
        assertCondition(
          pass,
          negate,
          `Expected ${formatValue(actual)} to contain ${formatValue(item)}`,
          `Expected ${formatValue(actual)} not to contain ${formatValue(item)}`
        );
      },
      toHaveLength(expected) {
        const len = actual != null ? actual.length : undefined;
        assertCondition(
          len === expected,
          negate,
          `Expected length ${expected}, got ${formatValue(len)}`,
          `Expected length not to be ${expected}`
        );
      },
      toMatch(pattern) {
        const str = String(actual);
        const pass = pattern instanceof RegExp ? pattern.test(str) : str.includes(String(pattern));
        assertCondition(
          pass,
          negate,
          `Expected ${formatValue(str)} to match ${formatValue(pattern)}`,
          `Expected ${formatValue(str)} not to match ${formatValue(pattern)}`
        );
      },
      toHaveProperty(keyPath, value) {
        const parts = Array.isArray(keyPath) ? keyPath : String(keyPath).split('.');
        let curr = actual;
        let exists = curr != null;
        for (const p of parts) {
          if (curr == null || !(p in Object(curr))) {
            exists = false;
            break;
          }
          curr = curr[p];
        }
        const pass = arguments.length >= 2 ? exists && deepEqual(curr, value, false) : exists;
        assertCondition(
          pass,
          negate,
          `Expected ${formatValue(actual)} to have property ${formatValue(keyPath)}`,
          `Expected ${formatValue(actual)} not to have property ${formatValue(keyPath)}`
        );
      },
      toThrow(expected) {
        if (typeof actual !== 'function') {
          throw new Error(`Expected a function for toThrow, got ${typeof actual}`);
        }
        let threw = false;
        let err;
        try {
          actual();
        } catch (e) {
          threw = true;
          err = e;
        }
        let pass = threw;
        if (threw && expected !== undefined) {
          const msg = err && err.message !== undefined ? String(err.message) : String(err);
          if (typeof expected === 'string') {
            pass = msg.includes(expected);
          } else if (expected instanceof RegExp) {
            pass = expected.test(msg);
          } else if (typeof expected === 'function') {
            pass = err instanceof expected;
          }
        }
        assertCondition(
          pass,
          negate,
          threw
            ? `Expected function to throw ${formatValue(expected)}, but threw ${formatValue(err)}`
            : `Expected function to throw`,
          `Expected function not to throw`
        );
      },
    };

    if (!negate) {
      Object.defineProperty(matchers, 'not', {
        get() {
          return createMatchers(actual, true);
        },
      });
      Object.defineProperty(matchers, 'resolves', {
        get() {
          return createAsyncMatchers(actual, false, false);
        },
      });
      Object.defineProperty(matchers, 'rejects', {
        get() {
          return createAsyncMatchers(actual, true, false);
        },
      });
    }

    return matchers;
  }

  function createAsyncMatchers(promise, expectReject, negate) {
    const base = createMatchers(undefined, false);
    const asyncMatchers = {};

    for (const key of Object.keys(base)) {
      asyncMatchers[key] = async function (...args) {
        if (expectReject) {
          let rejected = false;
          let reason;
          try {
            const val = await promise;
            throw new Error(`Expected promise to reject, but resolved with ${formatValue(val)}`);
          } catch (e) {
            if (e && e.message && e.message.startsWith('Expected promise to reject')) {
              throw e;
            }
            rejected = true;
            reason = e;
          }
          if (key === 'toThrow') {
            return createMatchers(() => {
              if (rejected) throw reason;
            }, negate).toThrow(...args);
          }
          return createMatchers(reason, negate)[key](...args);
        } else {
          const val = await promise;
          return createMatchers(val, negate)[key](...args);
        }
      };
    }

    if (!negate) {
      Object.defineProperty(asyncMatchers, 'not', {
        get() {
          return createAsyncMatchers(promise, expectReject, true);
        },
      });
    }

    return asyncMatchers;
  }

  function expect(actual) {
    return createMatchers(actual, false);
  }

  function mock(impl) {
    let defaultImpl = typeof impl === 'function' ? impl : () => undefined;
    const onceQueue = [];
    const fn = function (...args) {
      fn.mock.calls.push(args);
      const next = onceQueue.length > 0 ? onceQueue.shift() : defaultImpl;
      try {
        const value = next.apply(this, args);
        fn.mock.results.push({ type: 'return', value });
        return value;
      } catch (err) {
        fn.mock.results.push({ type: 'throw', value: err });
        throw err;
      }
    };
    fn.mock = { calls: [], results: [] };
    fn.mockImplementation = (newImpl) => {
      defaultImpl = newImpl;
      return fn;
    };
    fn.mockReturnValue = (val) => {
      defaultImpl = () => val;
      return fn;
    };
    fn.mockReturnValueOnce = (val) => {
      onceQueue.push(() => val);
      return fn;
    };
    fn.mockClear = () => {
      fn.mock.calls = [];
      fn.mock.results = [];
      return fn;
    };
    fn.mockReset = () => {
      fn.mockClear();
      onceQueue.length = 0;
      defaultImpl = () => undefined;
      return fn;
    };
    return fn;
  }

  function spyOn(obj, methodName) {
    const original = obj[methodName];
    const spy = mock(typeof original === 'function' ? original : undefined);
    obj[methodName] = spy;
    spy.mockRestore = () => {
      obj[methodName] = original;
    };
    return spy;
  }

  // Suite & test registration
  function createSuite(name, parent = null) {
    return {
      name,
      parent,
      children: [],
      tests: [],
      beforeAll: [],
      afterAll: [],
      beforeEach: [],
      afterEach: [],
      only: false,
      skip: false,
    };
  }

  const rootSuite = createSuite('');
  let currentSuite = rootSuite;
  let scheduled = false;

  function scheduleRun() {
    if (scheduled) return;
    scheduled = true;
    globalThis.setTimeout(() => {
      runAllTests();
    }, 0);
  }

  function describe(name, fn) {
    const suite = createSuite(String(name), currentSuite);
    currentSuite.children.push(suite);
    const prev = currentSuite;
    currentSuite = suite;
    try {
      fn();
    } finally {
      currentSuite = prev;
    }
    scheduleRun();
  }

  describe.skip = function (name, fn) {
    const suite = createSuite(String(name), currentSuite);
    suite.skip = true;
    currentSuite.children.push(suite);
    const prev = currentSuite;
    currentSuite = suite;
    try {
      fn();
    } finally {
      currentSuite = prev;
    }
    scheduleRun();
  };

  describe.only = function (name, fn) {
    const suite = createSuite(String(name), currentSuite);
    suite.only = true;
    currentSuite.children.push(suite);
    const prev = currentSuite;
    currentSuite = suite;
    try {
      fn();
    } finally {
      currentSuite = prev;
    }
    scheduleRun();
  };

  function test(name, fn) {
    currentSuite.tests.push({ name: String(name), fn, skip: false, only: false });
    scheduleRun();
  }

  test.skip = function (name, fn) {
    currentSuite.tests.push({ name: String(name), fn, skip: true, only: false });
    scheduleRun();
  };

  test.only = function (name, fn) {
    currentSuite.tests.push({ name: String(name), fn, skip: false, only: true });
    scheduleRun();
  };

  const it = test;

  function beforeAll(fn) {
    currentSuite.beforeAll.push(fn);
  }
  function afterAll(fn) {
    currentSuite.afterAll.push(fn);
  }
  function beforeEach(fn) {
    currentSuite.beforeEach.push(fn);
  }
  function afterEach(fn) {
    currentSuite.afterEach.push(fn);
  }

  function collectHooks(suite, hookName) {
    const chain = [];
    let s = suite;
    while (s) {
      chain.unshift(s);
      s = s.parent;
    }
    const hooks = [];
    if (hookName === 'beforeEach') {
      for (const node of chain) hooks.push(...node.beforeEach);
    } else {
      for (let i = chain.length - 1; i >= 0; i--) {
        hooks.push(...chain[i].afterEach);
      }
    }
    return hooks;
  }

  function hasAnyOnly(suite) {
    if (suite.only) return true;
    for (const t of suite.tests) {
      if (t.only) return true;
    }
    for (const c of suite.children) {
      if (hasAnyOnly(c)) return true;
    }
    return false;
  }

  async function runSuite(suite, prefix, onlyMode, stats) {
    const suiteLabel = prefix ? `${prefix} > ${suite.name}` : suite.name;
    if (suite.skip) {
      return;
    }

    for (const hook of suite.beforeAll) {
      await hook();
    }

    for (const t of suite.tests) {
      const fullName = suiteLabel ? `${suiteLabel} > ${t.name}` : t.name;
      if (t.skip || (onlyMode && !t.only && !suite.only)) {
        stats.skipped++;
        console.log(`  - ${fullName} (skipped)`);
        continue;
      }

      const start = performance.now();
      try {
        for (const hook of collectHooks(suite, 'beforeEach')) {
          await hook();
        }
        await t.fn();
        for (const hook of collectHooks(suite, 'afterEach')) {
          await hook();
        }
        const elapsed = (performance.now() - start).toFixed(2);
        stats.passed++;
        console.log(`  ✓ ${fullName} (${elapsed}ms)`);
      } catch (err) {
        try {
          for (const hook of collectHooks(suite, 'afterEach')) {
            await hook();
          }
        } catch (_) {}
        const elapsed = (performance.now() - start).toFixed(2);
        stats.failed++;
        console.log(`  ✗ ${fullName} (${elapsed}ms)`);
        const msg = err && err.stack ? err.stack : String(err);
        console.log(`    ${msg}`);
      }
    }

    for (const child of suite.children) {
      await runSuite(child, suiteLabel, onlyMode, stats);
    }

    for (const hook of suite.afterAll) {
      await hook();
    }
  }

  async function runAllTests() {
    const stats = { passed: 0, failed: 0, skipped: 0 };
    const start = performance.now();
    const onlyMode = hasAnyOnly(rootSuite);

    try {
      await runSuite(rootSuite, '', onlyMode, stats);
    } catch (err) {
      stats.failed++;
      console.error('Test runner hook error:', err);
    }

    const totalMs = (performance.now() - start).toFixed(2);
    const isRunner = globalThis.process && globalThis.process.env && globalThis.process.env.KOD_TEST_RUNNER === '1';

    if (typeof globalThis.__kod_report_test_result === 'function') {
      globalThis.__kod_report_test_result(stats.passed, stats.failed, stats.skipped);
    }

    if (!isRunner) {
      console.log(`\n${stats.passed} passed, ${stats.failed} failed, ${stats.skipped} skipped (${totalMs}ms)`);
      if (stats.failed > 0 && globalThis.process && typeof globalThis.process.exit === 'function') {
        globalThis.process.exit(1);
      }
    }
  }

  module.exports = {
    describe,
    test,
    it,
    beforeAll,
    afterAll,
    beforeEach,
    afterEach,
    expect,
    mock,
    spyOn,
  };
})();
