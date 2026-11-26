// Built-in node:diagnostics_channel implementation for KodKodJS

const channels = new Map();

class Channel {
  constructor(name) {
    this.name = name;
    this._subscribers = new Set();
  }

  get hasSubscribers() {
    return this._subscribers.size > 0;
  }

  publish(data) {
    if (this._subscribers.size === 0) return;
    for (const sub of this._subscribers) {
      try {
        sub(data, this.name);
      } catch (err) {
        console.error('Unhandled diagnostics_channel subscriber error:', err);
      }
    }
  }

  subscribe(onMessage) {
    if (typeof onMessage === 'function') {
      this._subscribers.add(onMessage);
    }
  }

  unsubscribe(onMessage) {
    return this._subscribers.delete(onMessage);
  }

  bindStore() {}
  unbindStore() {}
  runStores(context, fn, thisArg, ...args) {
    return fn.apply(thisArg, args);
  }
}

function channel(name) {
  const n = String(name);
  let ch = channels.get(n);
  if (!ch) {
    ch = new Channel(n);
    channels.set(n, ch);
  }
  return ch;
}

function hasSubscribers(name) {
  const ch = channels.get(String(name));
  return ch ? ch.hasSubscribers : false;
}

function subscribe(name, onMessage) {
  channel(name).subscribe(onMessage);
}

function unsubscribe(name, onMessage) {
  return channel(name).unsubscribe(onMessage);
}

module.exports = {
  Channel,
  channel,
  hasSubscribers,
  subscribe,
  unsubscribe
};
