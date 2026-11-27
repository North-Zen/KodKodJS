const { EventEmitter } = require('events');

class Interface extends EventEmitter {
  constructor(inputOrOptions, output, completer, terminal) {
    super();
    let input = inputOrOptions;
    let promptStr = '> ';
    if (
      inputOrOptions &&
      typeof inputOrOptions === 'object' &&
      typeof inputOrOptions.on !== 'function' &&
      !inputOrOptions.readable
    ) {
      input = inputOrOptions.input;
      output = inputOrOptions.output;
      if (typeof inputOrOptions.prompt === 'string') {
        promptStr = inputOrOptions.prompt;
      }
    }

    this.input = input || null;
    this.output = output || null;
    this._prompt = promptStr;
    this._buffer = '';
    this._closed = false;
    this._questionQueue = [];

    if (this.input && typeof this.input.on === 'function') {
      this._onData = (chunk) => {
        if (this._closed) return;
        const str = typeof chunk === 'string' ? chunk : chunk.toString('utf8');
        this._buffer += str;
        let idx;
        while ((idx = this._buffer.indexOf('\n')) !== -1) {
          let line = this._buffer.slice(0, idx);
          this._buffer = this._buffer.slice(idx + 1);
          if (line.endsWith('\r')) line = line.slice(0, -1);
          this._dispatchLine(line);
        }
      };

      this._onEnd = () => {
        if (this._closed) return;
        if (this._buffer.length > 0) {
          const remaining = this._buffer;
          this._buffer = '';
          this._dispatchLine(remaining);
        }
        this.close();
      };

      this.input.on('data', this._onData);
      this.input.on('end', this._onEnd);
    }
  }

  _dispatchLine(line) {
    if (this._questionQueue.length > 0) {
      const cb = this._questionQueue.shift();
      cb(line);
    } else {
      this.emit('line', line);
    }
  }

  setPrompt(prompt) {
    this._prompt = String(prompt);
  }

  getPrompt() {
    return this._prompt;
  }

  prompt() {
    if (!this._closed && this.output && typeof this.output.write === 'function') {
      this.output.write(this._prompt);
    }
  }

  question(query, cb) {
    if (this._closed) {
      if (typeof cb === 'function') cb('');
      return;
    }
    if (query && this.output && typeof this.output.write === 'function') {
      this.output.write(String(query));
    }
    if (typeof cb === 'function') {
      this._questionQueue.push(cb);
    }
  }

  write(data) {
    if (this._closed) return;
    if (typeof this._onData === 'function') {
      this._onData(String(data));
    } else {
      const str = String(data);
      this._buffer += str;
      let idx;
      while ((idx = this._buffer.indexOf('\n')) !== -1) {
        let line = this._buffer.slice(0, idx);
        this._buffer = this._buffer.slice(idx + 1);
        if (line.endsWith('\r')) line = line.slice(0, -1);
        this._dispatchLine(line);
      }
    }
  }

  pause() {
    if (this.input && typeof this.input.pause === 'function') {
      this.input.pause();
    }
    this.emit('pause');
    return this;
  }

  resume() {
    if (this.input && typeof this.input.resume === 'function') {
      this.input.resume();
    }
    this.emit('resume');
    return this;
  }

  close() {
    if (this._closed) return;
    this._closed = true;
    if (this.input && typeof this.input.removeListener === 'function') {
      if (this._onData) this.input.removeListener('data', this._onData);
      if (this._onEnd) this.input.removeListener('end', this._onEnd);
    }
    while (this._questionQueue.length > 0) {
      const cb = this._questionQueue.shift();
      cb('');
    }
    this.emit('close');
  }

  async *[Symbol.asyncIterator]() {
    const lines = [];
    let closed = this._closed;
    let resolveNext = null;

    const onLine = (line) => {
      if (resolveNext) {
        const r = resolveNext;
        resolveNext = null;
        r({ value: line, done: false });
      } else {
        lines.push(line);
      }
    };
    const onClose = () => {
      closed = true;
      if (resolveNext) {
        const r = resolveNext;
        resolveNext = null;
        r({ value: undefined, done: true });
      }
    };

    this.on('line', onLine);
    this.once('close', onClose);
    try {
      while (true) {
        if (lines.length > 0) {
          yield lines.shift();
        } else if (closed) {
          return;
        } else {
          const res = await new Promise((resolve) => {
            resolveNext = resolve;
          });
          if (res.done) return;
          yield res.value;
        }
      }
    } finally {
      this.removeListener('line', onLine);
      this.removeListener('close', onClose);
    }
  }
}

class PromisesInterface extends Interface {
  question(query) {
    return new Promise((resolve) => {
      super.question(query, resolve);
    });
  }
}

function createInterface(inputOrOptions, output, completer, terminal) {
  return new Interface(inputOrOptions, output, completer, terminal);
}

const promises = {
  Interface: PromisesInterface,
  createInterface(inputOrOptions, output, completer, terminal) {
    return new PromisesInterface(inputOrOptions, output, completer, terminal);
  },
};

module.exports = {
  Interface,
  createInterface,
  promises,
  clearLine: () => true,
  clearScreenDown: () => true,
  cursorTo: () => true,
  moveCursor: () => true,
};
