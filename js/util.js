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

const types = {
  isDate(v) { return Object.prototype.toString.call(v) === '[object Date]'; },
  isRegExp(v) { return Object.prototype.toString.call(v) === '[object RegExp]'; },
  isPromise(v) { return Boolean(v && typeof v.then === 'function'); },
  isNativeError(v) { return v instanceof Error; }
};

const util = {
  format,
  promisify,
  types,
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
