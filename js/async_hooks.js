// Built-in node:async_hooks implementation for KodKodJS

if (globalThis.__kod_als_current_snapshot === undefined) {
  globalThis.__kod_als_current_snapshot = null;
}

let __nextAsyncId = 2;

function getCurrentSnapshot() {
  return globalThis.__kod_als_current_snapshot || null;
}

function setCurrentSnapshot(snap) {
  globalThis.__kod_als_current_snapshot = snap || null;
}

function executionAsyncId() {
  const snap = getCurrentSnapshot();
  return snap ? snap.asyncId : 1;
}

function triggerAsyncId() {
  const snap = getCurrentSnapshot();
  return snap ? snap.triggerId : 0;
}

function executionAsyncResource() {
  const snap = getCurrentSnapshot();
  return (snap && snap.resource) || {};
}

globalThis.__kod_als_wrap = function(fn) {
  if (typeof fn !== 'function') return fn;
  const captured = getCurrentSnapshot();
  if (!captured) {
    return function(...args) {
      const prev = getCurrentSnapshot();
      if (prev === null) {
        return fn.apply(this, args);
      }
      setCurrentSnapshot(null);
      try {
        return fn.apply(this, args);
      } finally {
        setCurrentSnapshot(prev);
      }
    };
  }
  return function(...args) {
    const prev = getCurrentSnapshot();
    setCurrentSnapshot(captured);
    try {
      return fn.apply(this, args);
    } finally {
      setCurrentSnapshot(prev);
    }
  };
};

if (!Promise.prototype.__kod_als_patched) {
  const origThen = Promise.prototype.then;
  Promise.prototype.then = function(onFulfilled, onRejected) {
    const wrappedFulfilled = typeof onFulfilled === 'function' ? globalThis.__kod_als_wrap(onFulfilled) : onFulfilled;
    const wrappedRejected = typeof onRejected === 'function' ? globalThis.__kod_als_wrap(onRejected) : onRejected;
    return origThen.call(this, wrappedFulfilled, wrappedRejected);
  };
  Promise.prototype.__kod_als_patched = true;
}

class AsyncLocalStorage {
  constructor() {
    this._enabled = true;
  }

  static _snapshot() {
    return getCurrentSnapshot();
  }

  static _restore(snap, fn, ...args) {
    const prev = getCurrentSnapshot();
    setCurrentSnapshot(snap);
    try {
      return fn(...args);
    } finally {
      setCurrentSnapshot(prev);
    }
  }

  static snapshot() {
    const captured = getCurrentSnapshot();
    return function(fn, ...args) {
      return AsyncLocalStorage._restore(captured, fn, ...args);
    };
  }

  static bind(fn) {
    return globalThis.__kod_als_wrap(fn);
  }

  disable() {
    this._enabled = false;
    const snap = getCurrentSnapshot();
    if (snap && snap.map.has(this)) {
      const nextMap = new Map(snap.map);
      nextMap.delete(this);
      setCurrentSnapshot({
        map: nextMap,
        asyncId: snap.asyncId,
        triggerId: snap.triggerId,
        resource: snap.resource,
      });
    }
  }

  getStore() {
    if (!this._enabled) return undefined;
    const snap = getCurrentSnapshot();
    return snap ? snap.map.get(this) : undefined;
  }

  enterWith(store) {
    this._enabled = true;
    const prev = getCurrentSnapshot();
    const nextMap = prev ? new Map(prev.map) : new Map();
    nextMap.set(this, store);
    setCurrentSnapshot({
      map: nextMap,
      asyncId: prev ? prev.asyncId : 1,
      triggerId: prev ? prev.triggerId : 0,
      resource: prev ? prev.resource : undefined,
    });
  }

  run(store, callback, ...args) {
    if (typeof callback !== 'function') {
      throw new TypeError('The "callback" argument must be of type function');
    }
    this._enabled = true;
    const prev = getCurrentSnapshot();
    const nextMap = prev ? new Map(prev.map) : new Map();
    nextMap.set(this, store);
    const parentAsyncId = prev ? prev.asyncId : 1;
    const nextSnap = {
      map: nextMap,
      asyncId: ++__nextAsyncId,
      triggerId: parentAsyncId,
      resource: prev ? prev.resource : undefined,
    };
    setCurrentSnapshot(nextSnap);
    try {
      return callback(...args);
    } finally {
      setCurrentSnapshot(prev);
    }
  }

  exit(callback, ...args) {
    if (typeof callback !== 'function') {
      throw new TypeError('The "callback" argument must be of type function');
    }
    const prev = getCurrentSnapshot();
    if (!prev || !prev.map.has(this)) {
      return callback(...args);
    }
    const nextMap = new Map(prev.map);
    nextMap.delete(this);
    const nextSnap = {
      map: nextMap,
      asyncId: prev.asyncId,
      triggerId: prev.triggerId,
      resource: prev.resource,
    };
    setCurrentSnapshot(nextSnap);
    try {
      return callback(...args);
    } finally {
      setCurrentSnapshot(prev);
    }
  }
}

class AsyncResource {
  constructor(type, options = {}) {
    if (typeof type !== 'string' || !type) {
      throw new TypeError('The "type" argument must be a non-empty string');
    }
    this.type = type;
    this._asyncId = ++__nextAsyncId;
    if (typeof options === 'number') {
      this._triggerAsyncId = options;
    } else if (options && typeof options.triggerAsyncId === 'number') {
      this._triggerAsyncId = options.triggerAsyncId;
    } else {
      this._triggerAsyncId = executionAsyncId();
    }
    this._snapshot = getCurrentSnapshot();
  }

  asyncId() {
    return this._asyncId;
  }

  triggerAsyncId() {
    return this._triggerAsyncId;
  }

  runInAsyncScope(fn, thisArg, ...args) {
    if (typeof fn !== 'function') {
      throw new TypeError('The "fn" argument must be of type function');
    }
    const prev = getCurrentSnapshot();
    const nextSnap = {
      map: this._snapshot ? this._snapshot.map : new Map(),
      asyncId: this._asyncId,
      triggerId: this._triggerAsyncId,
      resource: this,
    };
    setCurrentSnapshot(nextSnap);
    try {
      return fn.apply(thisArg, args);
    } finally {
      setCurrentSnapshot(prev);
    }
  }

  bind(fn, thisArg) {
    if (typeof fn !== 'function') {
      throw new TypeError('The "fn" argument must be of type function');
    }
    const resource = this;
    const bound = function(...args) {
      return resource.runInAsyncScope(fn, thisArg !== undefined ? thisArg : this, ...args);
    };
    Object.defineProperty(bound, 'asyncResource', { value: resource });
    return bound;
  }

  emitDestroy() {
    return this;
  }

  static bind(fn, type, thisArg) {
    const resource = new AsyncResource(type || fn.name || 'bound-anonymous-fn');
    return resource.bind(fn, thisArg);
  }
}

function createHook() {
  return {
    enable() { return this; },
    disable() { return this; },
  };
}

module.exports = {
  AsyncLocalStorage,
  AsyncResource,
  executionAsyncId,
  triggerAsyncId,
  executionAsyncResource,
  createHook,
};
