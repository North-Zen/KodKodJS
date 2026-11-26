// Built-in node:events minimal stub
class EventEmitter {
  constructor() {
    this._events = Object.create(null);
  }

  on(event, listener) {
    if (!this._events[event]) {
      this._events[event] = [];
    }
    this._events[event].push(listener);
    return this;
  }

  emit(event, ...args) {
    const listeners = this._events[event];
    if (!listeners || listeners.length === 0) return false;
    for (const listener of listeners) {
      listener.apply(this, args);
    }
    return true;
  }

  off(event, listener) {
    const listeners = this._events[event];
    if (!listeners) return this;
    const index = listeners.indexOf(listener);
    if (index !== -1) {
      listeners.splice(index, 1);
    }
    return this;
  }
}

module.exports = EventEmitter;
module.exports.EventEmitter = EventEmitter;
