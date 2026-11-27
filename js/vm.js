const _contexts = new WeakSet();

function createContext(contextObject = {}) {
  if (contextObject === null || typeof contextObject !== 'object') {
    throw new TypeError('The "contextObject" argument must be an object.');
  }
  _contexts.add(contextObject);
  return contextObject;
}

function isContext(object) {
  return object !== null && typeof object === 'object' && _contexts.has(object);
}

function runInThisContext(code) {
  return (0, eval)(String(code));
}

function runInContext(code, contextifiedObject) {
  if (!isContext(contextifiedObject)) {
    throw new TypeError('The "contextifiedObject" argument must be an object created by vm.createContext().');
  }
  const proxy = new Proxy(contextifiedObject, {
    has(target, prop) {
      if (prop === Symbol.unscopables) return false;
      if (prop === 'eval' && !(prop in target)) return false;
      return true;
    },
    get(target, prop) {
      if (prop in target) return target[prop];
      return globalThis[prop];
    },
    set(target, prop, value) {
      target[prop] = value;
      return true;
    },
  });

  // Non-strict function so `with (proxy)` intercepts scope lookups and assignments.
  const runner = new Function(
    '__kod_vm_scope',
    'with (__kod_vm_scope) { return eval(' + JSON.stringify(String(code)) + '); }'
  );
  return runner(proxy);
}

function runInNewContext(code, contextObject = {}) {
  const ctx = isContext(contextObject) ? contextObject : createContext(contextObject);
  return runInContext(code, ctx);
}

class Script {
  constructor(code, options = {}) {
    this._code = String(code);
    this._filename = (options && options.filename) || 'evalmachine.<anonymous>';
  }

  runInThisContext() {
    return runInThisContext(this._code);
  }

  runInContext(contextifiedObject) {
    return runInContext(this._code, contextifiedObject);
  }

  runInNewContext(contextObject = {}) {
    return runInNewContext(this._code, contextObject);
  }
}

module.exports = {
  Script,
  createContext,
  isContext,
  runInThisContext,
  runInContext,
  runInNewContext,
};
