// Built-in node:events implementation for KodKodJS

class EventEmitter {
  constructor() {
    this._events = Object.create(null);
    this._maxListeners = undefined;
  }

  _initEvents() {
    if (!this._events) {
      this._events = Object.create(null);
    }
  }

  on(event, listener) {
    return this._addListener(event, listener, false);
  }

  addListener(event, listener) {
    return this._addListener(event, listener, false);
  }

  prependListener(event, listener) {
    return this._addListener(event, listener, true);
  }

  _addListener(event, listener, prepend) {
    if (typeof listener !== 'function') {
      throw new TypeError('The "listener" argument must be of type function');
    }
    this._initEvents();
    if (this._events['newListener']) {
      this.emit('newListener', event, listener.listener || listener);
    }
    if (!this._events[event]) {
      this._events[event] = [];
    }
    if (prepend) {
      this._events[event].unshift(listener);
    } else {
      this._events[event].push(listener);
    }
    return this;
  }

  once(event, listener) {
    return this._addOnce(event, listener, false);
  }

  prependOnceListener(event, listener) {
    return this._addOnce(event, listener, true);
  }

  _addOnce(event, listener, prepend) {
    if (typeof listener !== 'function') {
      throw new TypeError('The "listener" argument must be of type function');
    }
    const wrapper = (...args) => {
      this.off(event, wrapper);
      listener.apply(this, args);
    };
    wrapper.listener = listener;
    return this._addListener(event, wrapper, prepend);
  }

  emit(event, ...args) {
    if (!this._events) return false;
    const listeners = this._events[event];
    if (!listeners || listeners.length === 0) {
      if (event === 'error') {
        const er = args[0];
        if (er instanceof Error) throw er;
        const err = new Error('Unhandled error: ' + (er ? er.message || er : 'unspecified'));
        err.context = er;
        throw err;
      }
      return false;
    }
    const list = [...listeners];
    for (const listener of list) {
      listener.apply(this, args);
    }
    return true;
  }

  off(event, listener) {
    if (!this._events) return this;
    const listeners = this._events[event];
    if (!listeners) return this;
    const index = listeners.findIndex(l => l === listener || l.listener === listener);
    if (index !== -1) {
      const removed = listeners.splice(index, 1)[0];
      if (this._events['removeListener']) {
        this.emit('removeListener', event, removed.listener || removed);
      }
      if (listeners.length === 0) {
        delete this._events[event];
      }
    }
    return this;
  }

  removeListener(event, listener) {
    return this.off(event, listener);
  }

  removeAllListeners(event) {
    if (!this._events) return this;
    if (!this._events['removeListener']) {
      if (event) {
        delete this._events[event];
      } else {
        this._events = Object.create(null);
      }
      return this;
    }
    if (!event) {
      for (const key of Object.keys(this._events)) {
        if (key === 'removeListener') continue;
        this.removeAllListeners(key);
      }
      this.removeAllListeners('removeListener');
      this._events = Object.create(null);
      return this;
    }
    const listeners = this._events[event];
    if (listeners) {
      const list = [...listeners];
      for (let i = list.length - 1; i >= 0; i--) {
        this.off(event, list[i]);
      }
      delete this._events[event];
    }
    return this;
  }

  setMaxListeners(n) {
    if (typeof n !== 'number' || n < 0 || Number.isNaN(n)) {
      throw new RangeError('The value of "n" is out of range. It must be a non-negative number.');
    }
    this._maxListeners = n;
    return this;
  }

  getMaxListeners() {
    return this._maxListeners !== undefined ? this._maxListeners : EventEmitter.defaultMaxListeners;
  }

  listeners(event) {
    if (!this._events) return [];
    const list = this._events[event];
    if (!list) return [];
    return list.map(l => l.listener || l);
  }

  rawListeners(event) {
    if (!this._events) return [];
    const list = this._events[event];
    return list ? [...list] : [];
  }

  listenerCount(event) {
    if (!this._events) return 0;
    const list = this._events[event];
    return list ? list.length : 0;
  }

  eventNames() {
    if (!this._events) return [];
    return Reflect.ownKeys(this._events);
  }
}

EventEmitter.defaultMaxListeners = 10;
EventEmitter.listenerCount = function(emitter, event) {
  if (typeof emitter.listenerCount === 'function') {
    return emitter.listenerCount(event);
  }
  return EventEmitter.prototype.listenerCount.call(emitter, event);
};

module.exports = EventEmitter;
module.exports.EventEmitter = EventEmitter;
module.exports.default = EventEmitter;
