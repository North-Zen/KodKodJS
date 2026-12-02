const { EventEmitter } = require('events');

const ctx = JSON.parse(__kod_worker_get_context());
const isMainThread = Boolean(ctx.isMainThread);
const threadId = Number(ctx.threadId) || 0;
const workerData =
  ctx.workerDataJson !== null && ctx.workerDataJson !== undefined
    ? JSON.parse(ctx.workerDataJson)
    : null;

if (!globalThis.__active_workers) {
  globalThis.__active_workers = new Map();
}

class MessagePort extends EventEmitter {
  constructor() {
    super();
    this._peer = null;
    this._closed = false;
  }

  postMessage(value) {
    if (this._closed || !this._peer || this._peer._closed) return;
    let cloned = value;
    if (value !== undefined) {
      try {
        cloned = JSON.parse(JSON.stringify(value));
      } catch (_) {
        cloned = value;
      }
    }
    const peer = this._peer;
    setImmediate(() => {
      if (!peer._closed) {
        peer.emit('message', cloned);
      }
    });
  }

  close() {
    if (this._closed) return;
    this._closed = true;
    this.emit('close');
  }

  start() {}
  ref() { return this; }
  unref() { return this; }
}

class MessageChannel {
  constructor() {
    this.port1 = new MessagePort();
    this.port2 = new MessagePort();
    this.port1._peer = this.port2;
    this.port2._peer = this.port1;
  }
}

class ParentPort extends EventEmitter {
  constructor() {
    super();
    this._closed = false;
  }

  postMessage(value) {
    if (this._closed) return;
    const serialized = value === undefined ? 'null' : JSON.stringify(value);
    __kod_worker_post_to_parent(serialized);
  }

  close() {
    if (this._closed) return;
    this._closed = true;
    this.emit('close');
  }

  start() {}
  ref() { return this; }
  unref() { return this; }
}

const parentPort = isMainThread ? null : new ParentPort();
if (parentPort) {
  globalThis.__kod_worker_parent_port = parentPort;
}

class Worker extends EventEmitter {
  constructor(filenameOrCode, options = {}) {
    super();
    this._ref = true;
    this._exited = false;
    this._exitCode = null;
    this._exitResolvers = [];
    this._terminated = false;

    let script = String(filenameOrCode);
    if (typeof URL !== 'undefined' && filenameOrCode instanceof URL) {
      script = filenameOrCode.pathname || script;
    } else if (script.startsWith('file://')) {
      script = script.slice(7);
    }

    const opts = {
      eval: Boolean(options && options.eval),
      workerDataJson:
        options && options.workerData !== undefined
          ? JSON.stringify(options.workerData)
          : null,
    };

    const id = __kod_worker_spawn(script, JSON.stringify(opts));
    if (typeof id !== 'number' || id <= 0) {
      throw new Error('Failed to spawn worker thread');
    }
    this.threadId = id;
    globalThis.__active_workers.set(id, this);
  }

  postMessage(value) {
    if (this._exited || this._terminated) return;
    const serialized = value === undefined ? 'null' : JSON.stringify(value);
    __kod_worker_post_to_worker(this.threadId, serialized);
  }

  terminate() {
    if (this._exited) {
      return Promise.resolve(this._exitCode ?? 0);
    }
    if (!this._terminated) {
      this._terminated = true;
      __kod_worker_terminate(this.threadId);
    }
    return new Promise((resolve) => {
      this._exitResolvers.push(resolve);
    });
  }

  ref() {
    this._ref = true;
    return this;
  }

  unref() {
    this._ref = false;
    return this;
  }
}

module.exports = {
  isMainThread,
  threadId,
  workerData,
  parentPort,
  Worker,
  MessageChannel,
  MessagePort,
  SHARE_ENV: Symbol.for('nodejs.worker_threads.SHARE_ENV'),
};
