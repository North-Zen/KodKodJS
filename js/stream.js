// KodKodJS node:stream implementation
// Provides Stream, Readable, Writable, Duplex, Transform, PassThrough, pipeline, and finished.

const EventEmitter = require('node:events');

class Stream extends EventEmitter {
  constructor() {
    super();
  }

  pipe(dest, options) {
    const src = this;

    function onData(chunk) {
      if (dest.writable) {
        if (dest.write(chunk) === false && src.pause) {
          src.pause();
        }
      }
    }

    src.on('data', onData);

    function onDrain() {
      if (src.readable && src.resume) {
        src.resume();
      }
    }

    dest.on('drain', onDrain);

    if (!dest._isStdio && (!options || options.end !== false)) {
      src.once('end', () => {
        dest.end();
      });
    }

    let didCleanup = false;
    function cleanup() {
      if (didCleanup) return;
      didCleanup = true;
      src.removeListener('data', onData);
      dest.removeListener('drain', onDrain);
    }

    src.on('error', (err) => {
      cleanup();
      if (!dest.listenerCount('error')) {
        // Unhandled destination error
      }
    });

    dest.on('error', () => {
      cleanup();
    });

    dest.on('close', cleanup);
    dest.on('finish', cleanup);

    dest.emit('pipe', src);
    return dest;
  }
}

function chunkByteSize(chunk, objectMode) {
  if (objectMode) return 1;
  if (chunk && typeof chunk.byteLength === 'number') return chunk.byteLength;
  if (typeof chunk === 'string') return chunk.length;
  return 0;
}

class Readable extends Stream {
  constructor(options = {}) {
    super();
    this.readable = true;
    this.readableEnded = false;
    this.readableFlowing = null;
    this._objectMode = !!options.objectMode;
    this.readableHighWaterMark =
      options.highWaterMark !== undefined ? options.highWaterMark : (this._objectMode ? 16 : 16384);
    this._encoding = options.encoding || null;
    this._readableBuffer = [];
    this._readableLength = 0;
    this._reading = false;
    this._destroyed = false;
    this._endEmitted = false;
    this._flushScheduled = false;

    if (typeof options.read === 'function') {
      this._read = options.read;
    }
  }

  _read(size) {
    // Override in subclass
  }

  pause() {
    if (this.readableFlowing !== false) {
      this.readableFlowing = false;
      this.emit('pause');
    }
    return this;
  }

  resume() {
    if (this.readableFlowing !== true) {
      this.readableFlowing = true;
      this.emit('resume');
      // Like Node, start flowing on a later tick so that listeners attached right after
      // `on('data')` (for example 'end') are registered before anything is emitted.
      this._scheduleFlush();
    }
    return this;
  }

  _scheduleFlush() {
    if (this._flushScheduled) return;
    this._flushScheduled = true;
    queueMicrotask(() => {
      this._flushScheduled = false;
      this._flushBuffer();
    });
  }

  _emitEnd() {
    if (this._endEmitted) return;
    this._endEmitted = true;
    this.emit('end');
    this.emit('close');
  }

  isPaused() {
    return this.readableFlowing === false;
  }

  setEncoding(enc) {
    this._encoding = enc;
    return this;
  }

  push(chunk, encoding) {
    if (this._destroyed) return false;

    if (chunk === null) {
      this.readableEnded = true;
      // 'end' is only emitted once the stream is being consumed (flowing), never before.
      if (this._readableBuffer.length === 0 && this.readableFlowing === true && !this._flushScheduled) {
        this._emitEnd();
      }
      return false;
    }

    let formatted = chunk;
    if (typeof chunk === 'string' && !this._objectMode) {
      formatted = Buffer.from(chunk, encoding || this._encoding || 'utf8');
    }

    this._readableBuffer.push(formatted);
    this._readableLength += chunkByteSize(formatted, this._objectMode);

    if (this.readableFlowing) {
      this._flushBuffer();
    } else if (this.readableFlowing === null && this.listenerCount('data') > 0) {
      this.readableFlowing = true;
      this._scheduleFlush();
    }

    return this._readableLength < this.readableHighWaterMark;
  }

  _flushBuffer() {
    if (this._reading) return;
    this._reading = true;

    try {
      while (this.readableFlowing && this._readableBuffer.length > 0) {
        const chunk = this._readableBuffer.shift();
        this._readableLength = Math.max(0, this._readableLength - chunkByteSize(chunk, this._objectMode));
        let out = chunk;
        if (this._encoding && Buffer.isBuffer(chunk)) {
          out = chunk.toString(this._encoding);
        }
        this.emit('data', out);
      }

      if (this.readableFlowing && this.readableEnded && this._readableBuffer.length === 0) {
        this._emitEnd();
      }
    } finally {
      this._reading = false;
    }
  }

  read(size) {
    if (this._readableBuffer.length === 0) {
      this._read(size || this.readableHighWaterMark);
      if (this.readableEnded) this._emitEnd();
      return null;
    }
    const chunk = this._readableBuffer.shift();
    this._readableLength = Math.max(0, this._readableLength - chunkByteSize(chunk, this._objectMode));
    if (this.readableEnded && this._readableBuffer.length === 0) {
      this._emitEnd();
    }
    return chunk;
  }

  on(event, listener) {
    super.on(event, listener);
    if (event === 'data' && this.readableFlowing === null) {
      this.resume();
    }
    return this;
  }

  destroy(err) {
    if (this._destroyed) return this;
    this._destroyed = true;
    this.readable = false;
    if (err) {
      this.emit('error', err);
    }
    this.emit('close');
    return this;
  }

  static from(iterable, options) {
    const stream = new Readable(options);
    setTimeout(() => {
      try {
        if (Array.isArray(iterable)) {
          for (let i = 0; i < iterable.length; i++) {
            stream.push(iterable[i]);
          }
          stream.push(null);
        } else if (iterable && typeof iterable[Symbol.iterator] === 'function') {
          for (const item of iterable) {
            stream.push(item);
          }
          stream.push(null);
        } else {
          stream.push(iterable);
          stream.push(null);
        }
      } catch (err) {
        stream.destroy(err);
      }
    }, 0);
    return stream;
  }
}

function initWritableState(stream, options = {}) {
  stream.writable = true;
  stream.writableEnded = false;
  stream.writableFinished = false;
  stream._objectMode = !!options.objectMode;
  stream.writableHighWaterMark =
    options.highWaterMark !== undefined ? options.highWaterMark : (stream._objectMode ? 16 : 16384);
  stream._defaultEncoding = options.defaultEncoding || 'utf8';
  stream._writableBuffer = [];
  stream._writableLength = 0;
  stream.writableNeedDrain = false;
  stream._writing = false;
  stream._corked = 0;

  if (typeof options.write === 'function') {
    stream._write = options.write;
  }
  if (typeof options.final === 'function') {
    stream._final = options.final;
  }
}

class Writable extends Stream {
  constructor(options = {}) {
    super();
    this._destroyed = false;
    initWritableState(this, options);
  }

  get writableLength() {
    return this._writableLength;
  }

  _write(chunk, encoding, callback) {
    callback(null);
  }

  _final(callback) {
    callback(null);
  }

  write(chunk, encoding, callback) {
    if (typeof encoding === 'function') {
      callback = encoding;
      encoding = this._defaultEncoding;
    }
    encoding = encoding || this._defaultEncoding;

    if (this.writableEnded) {
      const err = new Error('write after end');
      if (typeof callback === 'function') callback(err);
      this.emit('error', err);
      return false;
    }

    let formatted = chunk;
    if (typeof chunk === 'string' && !this._objectMode) {
      formatted = Buffer.from(chunk, encoding);
    }

    const size = chunkByteSize(formatted, this._objectMode);
    this._writableLength += size;

    if (this._corked > 0 || this._writing) {
      this._writableBuffer.push({ chunk: formatted, encoding, callback, size });
      const ok = this._writableLength < this.writableHighWaterMark;
      if (!ok) this.writableNeedDrain = true;
      return ok;
    }

    let syncCompleted = false;
    let inWriteCall = true;
    this._writing = true;
    this._write(formatted, encoding, (err) => {
      this._writing = false;
      this._writableLength = Math.max(0, this._writableLength - size);
      if (err) {
        if (typeof callback === 'function') callback(err);
        this.emit('error', err);
        return;
      }
      if (typeof callback === 'function') callback(null);
      if (inWriteCall) {
        syncCompleted = true;
        return;
      }
      this._drain();
    });
    inWriteCall = false;

    if (syncCompleted && this._writableBuffer.length > 0 && this._corked === 0) {
      this._drain();
    }

    const ok = this._writableLength < this.writableHighWaterMark;
    if (!ok) this.writableNeedDrain = true;
    return ok;
  }

  _drain() {
    if (this._corked > 0 || this._writing) return;

    while (this._writableBuffer.length > 0 && !this._writing && this._corked === 0) {
      const next = this._writableBuffer.shift();
      let syncCompleted = false;
      let inWriteCall = true;
      this._writing = true;
      this._write(next.chunk, next.encoding, (err) => {
        this._writing = false;
        this._writableLength = Math.max(0, this._writableLength - next.size);
        if (err) {
          if (typeof next.callback === 'function') next.callback(err);
          this.emit('error', err);
          return;
        }
        if (typeof next.callback === 'function') next.callback(null);
        if (inWriteCall) {
          syncCompleted = true;
          return;
        }
        this._drain();
      });
      inWriteCall = false;
      if (!syncCompleted) {
        return;
      }
    }

    if (this._writableBuffer.length === 0 && !this._writing && this.writableNeedDrain && !this._destroyed && !this.writableEnded) {
      this.writableNeedDrain = false;
      this.emit('drain');
    }

    if (this.writableEnded && !this.writableFinished && this._writableBuffer.length === 0 && !this._writing) {
      this._completeEnd();
    }
  }

  cork() {
    this._corked++;
  }

  uncork() {
    if (this._corked > 0) {
      this._corked--;
      if (this._corked === 0) {
        this._drain();
      }
    }
  }

  end(chunk, encoding, callback) {
    if (typeof chunk === 'function') {
      callback = chunk;
      chunk = null;
    } else if (typeof encoding === 'function') {
      callback = encoding;
      encoding = null;
    }

    if (this.writableEnded) {
      if (typeof callback === 'function') {
        if (this.writableFinished) callback(null);
        else this.once('finish', callback);
      }
      return this;
    }

    if (chunk !== null && chunk !== undefined) {
      this.write(chunk, encoding);
    }

    this.writableEnded = true;

    if (!this._writing && this._writableBuffer.length === 0) {
      this._completeEnd(callback);
    } else if (typeof callback === 'function') {
      this.once('finish', callback);
    }

    return this;
  }

  _completeEnd(callback) {
    if (this.writableFinished) {
      if (typeof callback === 'function') callback(null);
      return;
    }
    this._final((err) => {
      if (err) {
        this.emit('error', err);
        if (typeof callback === 'function') callback(err);
        return;
      }
      this.writableFinished = true;
      this.emit('finish');
      this.emit('close');
      if (typeof callback === 'function') callback(null);
    });
  }

  destroy(err) {
    if (this._destroyed) return this;
    this._destroyed = true;
    this.writable = false;
    if (err) {
      this.emit('error', err);
    }
    this.emit('close');
    return this;
  }
}

class Duplex extends Readable {
  constructor(options = {}) {
    super(options);
    initWritableState(this, options);
  }
}

Object.defineProperty(Duplex.prototype, 'writableLength', {
  get() {
    return this._writableLength;
  },
  configurable: true
});

for (const key of Object.getOwnPropertyNames(Writable.prototype)) {
  if (key !== 'constructor') {
    Duplex.prototype[key] = Writable.prototype[key];
  }
}

class Transform extends Duplex {
  constructor(options = {}) {
    super(options);
    if (typeof options.transform === 'function') {
      this._transform = options.transform;
    }
    if (typeof options.flush === 'function') {
      this._flush = options.flush;
    }
  }

  _transform(chunk, encoding, callback) {
    this.push(chunk);
    callback(null);
  }

  _flush(callback) {
    callback(null);
  }

  _write(chunk, encoding, callback) {
    this._transform(chunk, encoding, (err, data) => {
      if (err) return callback(err);
      if (data !== undefined && data !== null) {
        this.push(data);
      }
      callback(null);
    });
  }

  _final(callback) {
    this._flush((err, data) => {
      if (err) return callback(err);
      if (data !== undefined && data !== null) {
        this.push(data);
      }
      this.push(null);
      callback(null);
    });
  }
}

class PassThrough extends Transform {
  _transform(chunk, encoding, callback) {
    this.push(chunk);
    callback(null);
  }
}

function pipeline(...args) {
  let callback = null;
  if (typeof args[args.length - 1] === 'function') {
    callback = args.pop();
  }

  const streams = args.flat();
  if (streams.length < 2) {
    throw new Error('pipeline requires at least 2 streams');
  }

  let errorHandled = false;
  function onError(err) {
    if (errorHandled) return;
    errorHandled = true;
    for (const s of streams) {
      if (s.destroy) s.destroy(err);
    }
    if (callback) callback(err);
  }

  for (let i = 0; i < streams.length - 1; i++) {
    const src = streams[i];
    const dest = streams[i + 1];

    src.on('error', onError);
    src.pipe(dest);
  }

  const last = streams[streams.length - 1];
  last.on('error', onError);
  last.on('finish', () => {
    if (!errorHandled && callback) {
      callback(null);
    }
  });

  if (!callback) {
    return new Promise((resolve, reject) => {
      callback = (err) => {
        if (err) reject(err);
        else resolve();
      };
    });
  }

  return last;
}

function finished(stream, options, callback) {
  if (typeof options === 'function') {
    callback = options;
    options = {};
  }

  let done = false;
  function cleanup(err) {
    if (done) return;
    done = true;
    stream.removeListener('finish', onFinish);
    stream.removeListener('end', onEnd);
    stream.removeListener('close', onClose);
    stream.removeListener('error', onError);
    if (callback) callback(err);
  }

  function onFinish() { cleanup(null); }
  function onEnd() { cleanup(null); }
  function onClose() { cleanup(null); }
  function onError(err) { cleanup(err); }

  stream.once('finish', onFinish);
  stream.once('end', onEnd);
  stream.once('close', onClose);
  stream.once('error', onError);

  if (!callback) {
    return new Promise((resolve, reject) => {
      callback = (err) => {
        if (err) reject(err);
        else resolve();
      };
    });
  }
}

module.exports = Stream;
module.exports.Stream = Stream;
module.exports.Readable = Readable;
module.exports.Writable = Writable;
module.exports.Duplex = Duplex;
module.exports.Transform = Transform;
module.exports.PassThrough = PassThrough;
module.exports.pipeline = pipeline;
module.exports.finished = finished;
module.exports.promises = {
  pipeline,
  finished
};
