// Built-in node:events implementation for KodKodJS
class EventEmitter {
  constructor() {
    this._events = Object.create(null);
  }

  on(event, listener) {
    if (typeof listener !== 'function') {
      throw new TypeError('The "listener" argument must be of type function');
    }
    if (!this._events[event]) {
      this._events[event] = [];
    }
    this._events[event].push(listener);
    return this;
  }

  addListener(event, listener) {
    return this.on(event, listener);
  }

  once(event, listener) {
    if (typeof listener !== 'function') {
      throw new TypeError('The "listener" argument must be of type function');
    }
    const wrapper = (...args) => {
      this.off(event, wrapper);
      listener.apply(this, args);
    };
    wrapper.listener = listener;
    this.on(event, wrapper);
    return this;
  }

  emit(event, ...args) {
    const listeners = this._events[event];
    if (!listeners || listeners.length === 0) return false;
    // Copy listeners to avoid mutations during iteration
    const list = [...listeners];
    for (const listener of list) {
      try {
        listener.apply(this, args);
      } catch (err) {
        if (event === 'error') throw err;
        console.error('Unhandled error in event listener:', err ? ((err.name || 'Error') + ': ' + (err.message || '') + '\n' + (err.stack || '')) : err);
      }
    }
    return true;
  }

  off(event, listener) {
    const listeners = this._events[event];
    if (!listeners) return this;
    const index = listeners.findIndex(l => l === listener || l.listener === listener);
    if (index !== -1) {
      listeners.splice(index, 1);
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
    if (event) {
      delete this._events[event];
    } else {
      this._events = Object.create(null);
    }
    return this;
  }

  listenerCount(event) {
    const listeners = this._events[event];
    return listeners ? listeners.length : 0;
  }

  rawListeners(event) {
    const listeners = this._events[event];
    return listeners ? [...listeners] : [];
  }
}

module.exports = EventEmitter;
module.exports.EventEmitter = EventEmitter;
module.exports.default = EventEmitter;
