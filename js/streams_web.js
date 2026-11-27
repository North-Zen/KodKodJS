// WHATWG Streams implementation for KodKodJS (globalThis + node:stream/web)

class CountQueuingStrategy {
  constructor(options = {}) {
    this.highWaterMark = options.highWaterMark !== undefined ? Number(options.highWaterMark) : 1;
  }
  size() {
    return 1;
  }
}

class ByteLengthQueuingStrategy {
  constructor(options = {}) {
    this.highWaterMark = options.highWaterMark !== undefined ? Number(options.highWaterMark) : 0;
  }
  size(chunk) {
    return chunk ? chunk.byteLength : 0;
  }
}

class ReadableStreamDefaultController {
  constructor(stream) {
    this._stream = stream;
  }

  get desiredSize() {
    if (this._stream._state === 'errored') return null;
    if (this._stream._state === 'closed') return 0;
    return this._stream._highWaterMark - this._stream._totalQueuedSize;
  }

  enqueue(chunk) {
    if (this._stream._state !== 'readable' || this._stream._closeRequested) {
      throw new TypeError('Cannot enqueue into a closed or errored ReadableStream');
    }
    const size = this._stream._sizeAlgorithm(chunk);
    if (this._stream._readRequests.length > 0) {
      const req = this._stream._readRequests.shift();
      req.resolve({ value: chunk, done: false });
    } else {
      this._stream._queue.push({ value: chunk, size });
      this._stream._totalQueuedSize += size;
    }
  }

  close() {
    if (this._stream._closeRequested || this._stream._state !== 'readable') {
      throw new TypeError('Cannot close a closed or errored ReadableStream');
    }
    this._stream._closeRequested = true;
    if (this._stream._queue.length === 0) {
      this._stream._close();
    }
  }

  error(e) {
    this._stream._error(e);
  }
}

class ReadableStreamDefaultReader {
  constructor(stream) {
    if (!(stream instanceof ReadableStream)) {
      throw new TypeError('ReadableStreamDefaultReader requires a ReadableStream');
    }
    if (stream.locked) {
      throw new TypeError('ReadableStream is already locked');
    }
    this._stream = stream;
    stream._reader = this;
    this._closedPromise = new Promise((resolve, reject) => {
      this._closedResolve = resolve;
      this._closedReject = reject;
    });
    // Prevent unhandled rejection if caller doesn't attach .catch to closed
    this._closedPromise.catch(() => {});

    if (stream._state === 'closed') {
      this._closedResolve(undefined);
    } else if (stream._state === 'errored') {
      this._closedReject(stream._storedError);
    }
  }

  get closed() {
    return this._closedPromise;
  }

  read() {
    if (!this._stream) {
      return Promise.reject(new TypeError('Reader has been released'));
    }
    const stream = this._stream;
    if (stream._state === 'errored') {
      return Promise.reject(stream._storedError);
    }
    if (stream._queue.length > 0) {
      const item = stream._queue.shift();
      stream._totalQueuedSize -= item.size;
      if (stream._closeRequested && stream._queue.length === 0) {
        stream._close();
      } else {
        stream._callPullIfNeeded();
      }
      return Promise.resolve({ value: item.value, done: false });
    }
    if (stream._state === 'closed') {
      return Promise.resolve({ value: undefined, done: true });
    }
    return new Promise((resolve, reject) => {
      stream._readRequests.push({ resolve, reject });
      stream._callPullIfNeeded();
    });
  }

  releaseLock() {
    if (!this._stream) return;
    if (this._stream._readRequests.length > 0) {
      throw new TypeError('Cannot release lock while read requests are pending');
    }
    this._stream._reader = null;
    this._stream = null;
  }

  cancel(reason) {
    if (!this._stream) {
      return Promise.reject(new TypeError('Reader has been released'));
    }
    return this._stream._cancel(reason);
  }
}

class ReadableStream {
  constructor(underlyingSource = {}, strategy = {}) {
    this._state = 'readable';
    this._storedError = undefined;
    this._queue = [];
    this._totalQueuedSize = 0;
    this._readRequests = [];
    this._closeRequested = false;
    this._pulling = false;
    this._pullAgain = false;
    this._started = false;
    this._reader = null;
    this._underlyingSource = underlyingSource || {};

    this._highWaterMark = strategy && strategy.highWaterMark !== undefined ? Number(strategy.highWaterMark) : 1;
    this._sizeAlgorithm = strategy && typeof strategy.size === 'function' ? strategy.size : () => 1;

    this._controller = new ReadableStreamDefaultController(this);

    const start = this._underlyingSource.start;
    if (typeof start === 'function') {
      Promise.resolve().then(() => start.call(this._underlyingSource, this._controller)).then(
        () => {
          this._started = true;
          this._callPullIfNeeded();
        },
        (err) => this._error(err)
      );
    } else {
      this._started = true;
      Promise.resolve().then(() => this._callPullIfNeeded());
    }
  }

  get locked() {
    return this._reader !== null;
  }

  _callPullIfNeeded() {
    if (!this._started || this._state !== 'readable' || this._closeRequested) return;
    const pull = this._underlyingSource.pull;
    if (typeof pull !== 'function') return;
    const shouldPull = this._readRequests.length > 0 || this._controller.desiredSize > 0;
    if (!shouldPull) return;
    if (this._pulling) {
      this._pullAgain = true;
      return;
    }
    this._pulling = true;
    Promise.resolve()
      .then(() => pull.call(this._underlyingSource, this._controller))
      .then(
        () => {
          this._pulling = false;
          if (this._pullAgain) {
            this._pullAgain = false;
            this._callPullIfNeeded();
          }
        },
        (err) => {
          this._pulling = false;
          this._error(err);
        }
      );
  }

  _close() {
    if (this._state !== 'readable') return;
    this._state = 'closed';
    while (this._readRequests.length > 0) {
      const req = this._readRequests.shift();
      req.resolve({ value: undefined, done: true });
    }
    if (this._reader) {
      this._reader._closedResolve(undefined);
    }
  }

  _error(e) {
    if (this._state !== 'readable') return;
    this._state = 'errored';
    this._storedError = e;
    this._queue = [];
    this._totalQueuedSize = 0;
    while (this._readRequests.length > 0) {
      const req = this._readRequests.shift();
      req.reject(e);
    }
    if (this._reader) {
      this._reader._closedReject(e);
    }
  }

  _cancel(reason) {
    if (this._state === 'closed') return Promise.resolve(undefined);
    if (this._state === 'errored') return Promise.reject(this._storedError);
    this._queue = [];
    this._totalQueuedSize = 0;
    this._close();
    const cancel = this._underlyingSource.cancel;
    if (typeof cancel === 'function') {
      return Promise.resolve().then(() => cancel.call(this._underlyingSource, reason));
    }
    return Promise.resolve(undefined);
  }

  cancel(reason) {
    if (this.locked) {
      return Promise.reject(new TypeError('Cannot cancel a locked ReadableStream'));
    }
    return this._cancel(reason);
  }

  getReader() {
    return new ReadableStreamDefaultReader(this);
  }

  pipeTo(destination, options = {}) {
    if (!(destination instanceof WritableStream)) {
      return Promise.reject(new TypeError('pipeTo requires a WritableStream'));
    }
    const reader = this.getReader();
    const writer = destination.getWriter();
    const preventClose = Boolean(options.preventClose);
    const preventAbort = Boolean(options.preventAbort);
    const preventCancel = Boolean(options.preventCancel);
    const signal = options.signal;

    return new Promise((resolve, reject) => {
      let aborted = false;
      const cleanup = () => {
        try { reader.releaseLock(); } catch {}
        try { writer.releaseLock(); } catch {}
      };

      if (signal) {
        if (signal.aborted) {
          aborted = true;
          const err = signal.reason || new DOMException('Aborted', 'AbortError');
          if (!preventAbort) writer.abort(err).catch(() => {});
          if (!preventCancel) reader.cancel(err).catch(() => {});
          cleanup();
          reject(err);
          return;
        }
        signal.addEventListener('abort', () => {
          aborted = true;
          const err = signal.reason || new DOMException('Aborted', 'AbortError');
          if (!preventAbort) writer.abort(err).catch(() => {});
          if (!preventCancel) reader.cancel(err).catch(() => {});
          cleanup();
          reject(err);
        }, { once: true });
      }

      const pump = () => {
        if (aborted) return;
        reader.read().then(
          ({ value, done }) => {
            if (aborted) return;
            if (done) {
              if (!preventClose) {
                writer.close().then(
                  () => { cleanup(); resolve(); },
                  (err) => { cleanup(); reject(err); }
                );
              } else {
                cleanup();
                resolve();
              }
              return;
            }
            writer.ready.then(
              () => writer.write(value),
              (err) => { throw err; }
            ).then(
              pump,
              (err) => {
                if (!preventCancel) reader.cancel(err).catch(() => {});
                cleanup();
                reject(err);
              }
            );
          },
          (err) => {
            if (!preventAbort) writer.abort(err).catch(() => {});
            cleanup();
            reject(err);
          }
        );
      };
      pump();
    });
  }

  pipeThrough(transform, options = {}) {
    if (!transform || !transform.writable || !transform.readable) {
      throw new TypeError('pipeThrough requires a { writable, readable } TransformStream');
    }
    this.pipeTo(transform.writable, options).catch(() => {});
    return transform.readable;
  }

  tee() {
    const reader = this.getReader();
    let closed = false;
    let canceled1 = false;
    let canceled2 = false;
    let reason1;
    let reason2;
    let ctrl1;
    let ctrl2;
    let reading = false;

    const pull = () => {
      if (reading || closed) return;
      reading = true;
      reader.read().then(
        ({ value, done }) => {
          reading = false;
          if (done) {
            closed = true;
            if (!canceled1) ctrl1.close();
            if (!canceled2) ctrl2.close();
            return;
          }
          if (!canceled1) ctrl1.enqueue(value);
          if (!canceled2) ctrl2.enqueue(value);
        },
        (err) => {
          reading = false;
          if (!canceled1) ctrl1.error(err);
          if (!canceled2) ctrl2.error(err);
        }
      );
    };

    const branch1 = new ReadableStream({
      start(c) { ctrl1 = c; },
      pull,
      cancel(r) {
        canceled1 = true;
        reason1 = r;
        if (canceled2) return reader.cancel([reason1, reason2]);
      }
    });

    const branch2 = new ReadableStream({
      start(c) { ctrl2 = c; },
      pull,
      cancel(r) {
        canceled2 = true;
        reason2 = r;
        if (canceled1) return reader.cancel([reason1, reason2]);
      }
    });

    return [branch1, branch2];
  }

  async *[Symbol.asyncIterator]() {
    const reader = this.getReader();
    try {
      while (true) {
        const { value, done } = await reader.read();
        if (done) return;
        yield value;
      }
    } finally {
      reader.releaseLock();
    }
  }

  static from(iterable) {
    const iterator = iterable[Symbol.asyncIterator]
      ? iterable[Symbol.asyncIterator]()
      : iterable[Symbol.iterator]();
    return new ReadableStream({
      async pull(controller) {
        const { value, done } = await iterator.next();
        if (done) {
          controller.close();
        } else {
          controller.enqueue(value);
        }
      },
      async cancel(reason) {
        if (typeof iterator.return === 'function') {
          await iterator.return(reason);
        }
      }
    });
  }
}

class WritableStreamDefaultController {
  constructor(stream) {
    this._stream = stream;
  }
  error(e) {
    this._stream._error(e);
  }
}

class WritableStreamDefaultWriter {
  constructor(stream) {
    if (!(stream instanceof WritableStream)) {
      throw new TypeError('WritableStreamDefaultWriter requires a WritableStream');
    }
    if (stream.locked) {
      throw new TypeError('WritableStream is already locked');
    }
    this._stream = stream;
    stream._writer = this;
    this._closedPromise = new Promise((resolve, reject) => {
      this._closedResolve = resolve;
      this._closedReject = reject;
    });
    this._closedPromise.catch(() => {});

    if (stream._state === 'closed') {
      this._closedResolve(undefined);
    } else if (stream._state === 'errored') {
      this._closedReject(stream._storedError);
    }
  }

  get closed() {
    return this._closedPromise;
  }

  get ready() {
    if (!this._stream) return Promise.reject(new TypeError('Writer has been released'));
    if (this._stream._state === 'errored') return Promise.reject(this._stream._storedError);
    return Promise.resolve(undefined);
  }

  get desiredSize() {
    if (!this._stream) throw new TypeError('Writer has been released');
    if (this._stream._state === 'errored') return null;
    if (this._stream._state === 'closed') return 0;
    return this._stream._highWaterMark;
  }

  write(chunk) {
    if (!this._stream) return Promise.reject(new TypeError('Writer has been released'));
    return this._stream._write(chunk);
  }

  close() {
    if (!this._stream) return Promise.reject(new TypeError('Writer has been released'));
    return this._stream._close();
  }

  abort(reason) {
    if (!this._stream) return Promise.reject(new TypeError('Writer has been released'));
    return this._stream._abort(reason);
  }

  releaseLock() {
    if (!this._stream) return;
    this._stream._writer = null;
    this._stream = null;
  }
}

class WritableStream {
  constructor(underlyingSink = {}, strategy = {}) {
    this._state = 'writable';
    this._storedError = undefined;
    this._writer = null;
    this._underlyingSink = underlyingSink || {};
    this._highWaterMark = strategy && strategy.highWaterMark !== undefined ? Number(strategy.highWaterMark) : 1;
    this._controller = new WritableStreamDefaultController(this);
    this._writeQueue = Promise.resolve();

    const start = this._underlyingSink.start;
    if (typeof start === 'function') {
      this._writeQueue = Promise.resolve().then(() => start.call(this._underlyingSink, this._controller)).catch((err) => {
        this._error(err);
      });
    }
  }

  get locked() {
    return this._writer !== null;
  }

  _write(chunk) {
    if (this._state === 'errored') return Promise.reject(this._storedError);
    if (this._state !== 'writable') return Promise.reject(new TypeError('WritableStream is closed or closing'));

    const writeFn = this._underlyingSink.write;
    const p = this._writeQueue.then(() => {
      if (this._state === 'errored') throw this._storedError;
      if (typeof writeFn === 'function') {
        return writeFn.call(this._underlyingSink, chunk, this._controller);
      }
    });
    this._writeQueue = p.catch(() => {});
    return p;
  }

  _close() {
    if (this._state === 'errored') return Promise.reject(this._storedError);
    if (this._state !== 'writable') return Promise.reject(new TypeError('WritableStream is already closed or closing'));
    this._state = 'closing';

    const closeFn = this._underlyingSink.close;
    const p = this._writeQueue.then(() => {
      if (this._state === 'errored') throw this._storedError;
      if (typeof closeFn === 'function') {
        return closeFn.call(this._underlyingSink);
      }
    }).then(() => {
      this._state = 'closed';
      if (this._writer) this._writer._closedResolve(undefined);
    });
    this._writeQueue = p.catch((err) => {
      this._error(err);
    });
    return p;
  }

  _abort(reason) {
    if (this._state === 'closed') return Promise.resolve(undefined);
    if (this._state === 'errored') return Promise.resolve(undefined);
    this._error(reason);
    const abortFn = this._underlyingSink.abort;
    if (typeof abortFn === 'function') {
      return Promise.resolve().then(() => abortFn.call(this._underlyingSink, reason));
    }
    return Promise.resolve(undefined);
  }

  _error(e) {
    if (this._state === 'closed' || this._state === 'errored') return;
    this._state = 'errored';
    this._storedError = e;
    if (this._writer) {
      this._writer._closedReject(e);
    }
  }

  getWriter() {
    return new WritableStreamDefaultWriter(this);
  }

  abort(reason) {
    if (this.locked) return Promise.reject(new TypeError('Cannot abort a locked WritableStream'));
    return this._abort(reason);
  }

  close() {
    if (this.locked) return Promise.reject(new TypeError('Cannot close a locked WritableStream'));
    return this._close();
  }
}

class TransformStreamDefaultController {
  constructor(readableController, writableController) {
    this._readableController = readableController;
    this._writableController = writableController;
  }
  get desiredSize() {
    return this._readableController.desiredSize;
  }
  enqueue(chunk) {
    this._readableController.enqueue(chunk);
  }
  terminate() {
    this._readableController.close();
  }
  error(reason) {
    this._readableController.error(reason);
    this._writableController.error(reason);
  }
}

class TransformStream {
  constructor(transformer = {}, writableStrategy = {}, readableStrategy = {}) {
    let readableCtrl;
    let writableCtrl;
    let transformCtrl;

    this.readable = new ReadableStream(
      {
        start(c) {
          readableCtrl = c;
        },
        cancel(reason) {
          if (writableCtrl) writableCtrl.error(reason);
        }
      },
      readableStrategy
    );

    this.writable = new WritableStream(
      {
        start(c) {
          writableCtrl = c;
          transformCtrl = new TransformStreamDefaultController(readableCtrl, writableCtrl);
          if (typeof transformer.start === 'function') {
            return transformer.start(transformCtrl);
          }
        },
        write(chunk) {
          if (typeof transformer.transform === 'function') {
            return transformer.transform(chunk, transformCtrl);
          }
          transformCtrl.enqueue(chunk);
        },
        close() {
          if (typeof transformer.flush === 'function') {
            return Promise.resolve(transformer.flush(transformCtrl)).then(() => {
              if (this._readableClosed !== true) {
                try { readableCtrl.close(); } catch {}
              }
            });
          }
          try { readableCtrl.close(); } catch {}
        },
        abort(reason) {
          try { readableCtrl.error(reason); } catch {}
        }
      },
      writableStrategy
    );
  }
}

module.exports = {
  ReadableStream,
  ReadableStreamDefaultReader,
  ReadableStreamDefaultController,
  WritableStream,
  WritableStreamDefaultWriter,
  WritableStreamDefaultController,
  TransformStream,
  TransformStreamDefaultController,
  CountQueuingStrategy,
  ByteLengthQueuingStrategy
};
