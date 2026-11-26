// Built-in node:util implementation for KodKodJS

function format(f, ...args) {
  if (typeof f !== 'string') {
    const objects = [f, ...args].map(arg => typeof arg === 'object' ? JSON.stringify(arg) : String(arg));
    return objects.join(' ');
  }

  let i = 0;
  const len = args.length;
  let str = f.replace(/%[sdj%]/g, (match) => {
    if (match === '%%') return '%';
    if (i >= len) return match;
    const arg = args[i++];
    if (match === '%s') return String(arg);
    if (match === '%d') return Number(arg);
    if (match === '%j') {
      try { return JSON.stringify(arg); } catch (_) { return '[Circular]'; }
    }
    return match;
  });

  for (; i < len; ++i) {
    const arg = args[i];
    str += ' ' + (typeof arg === 'object' ? JSON.stringify(arg) : String(arg));
  }
  return str;
}

function promisify(orig) {
  if (typeof orig !== 'function') {
    throw new TypeError('The "original" argument must be of type function');
  }

  function fn(...args) {
    return new Promise((resolve, reject) => {
      orig.call(this, ...args, (err, ...values) => {
        if (err) return reject(err);
        if (values.length <= 1) return resolve(values[0]);
        resolve(values);
      });
    });
  }
  Object.setPrototypeOf(fn, Object.getPrototypeOf(orig));
  return fn;
}

function inherits(ctor, superCtor) {
  if (ctor === undefined || ctor === null)
    throw new TypeError('The constructor to "inherits" must not be empty');
  if (superCtor === undefined || superCtor === null)
    throw new TypeError('The super constructor to "inherits" must not be empty');
  if (superCtor.prototype === undefined)
    throw new TypeError('The super constructor to "inherits" must have a prototype');

  ctor.super_ = superCtor;
  Object.setPrototypeOf(ctor.prototype, superCtor.prototype);
}

function deprecate(fn, msg, code) {
  let warned = false;
  return function deprecated(...args) {
    if (!warned) {
      warned = true;
      if (code) {
        console.warn(`[${code}] DeprecationWarning: ${msg}`);
      } else {
        console.warn(`DeprecationWarning: ${msg}`);
      }
    }
    return fn.apply(this, args);
  };
}

function callbackify(original) {
  if (typeof original !== 'function') {
    throw new TypeError('The "original" argument must be of type function');
  }
  return function(...args) {
    const maybeCb = args[args.length - 1];
    const cb = typeof maybeCb === 'function' ? args.pop() : null;
    original.apply(this, args)
      .then(res => {
        if (cb) cb(null, res);
      })
      .catch(err => {
        if (cb) cb(err);
      });
  };
}

const types = {
  isDate(v) { return Object.prototype.toString.call(v) === '[object Date]'; },
  isRegExp(v) { return Object.prototype.toString.call(v) === '[object RegExp]'; },
  isPromise(v) { return Boolean(v && typeof v.then === 'function'); },
  isNativeError(v) { return v instanceof Error; }
};

const util = {
  format,
  promisify,
  inherits,
  deprecate,
  callbackify,
  types,
  get TextEncoder() { return globalThis.TextEncoder; },
  get TextDecoder() { return globalThis.TextDecoder; },
  inspect(obj) {
    if (typeof obj === 'string') return `'${obj}'`;
    if (typeof obj === 'object') {
      try { return JSON.stringify(obj, null, 2); } catch (_) { return '[Object]'; }
    }
    return String(obj);
  }
};

module.exports = util;
module.exports.default = util;
