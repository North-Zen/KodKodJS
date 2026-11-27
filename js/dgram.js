// Built-in node:dgram implementation for KodKodJS
const EventEmitter = require('events');
const { Buffer } = require('node:buffer');

class Socket extends EventEmitter {
  constructor(typeOrOptions, callback) {
    super();
    let type = 'udp4';
    if (typeof typeOrOptions === 'string') {
      type = typeOrOptions;
    } else if (typeOrOptions && typeof typeOrOptions === 'object') {
      type = typeOrOptions.type || 'udp4';
    }
    this._type = type;
    this._closed = false;
    this._bound = false;
    this._ref = true;
    this._id = typeof __kod_dgram_create === 'function' ? __kod_dgram_create(type) : 0;

    if (typeof callback === 'function') {
      this.on('message', callback);
    }
  }

  bind(port, address, callback) {
    if (this._closed) {
      throw new Error('Socket is closed');
    }
    let bindPort = 0;
    let bindAddr = this._type === 'udp6' ? '::' : '0.0.0.0';
    let cb = callback;

    if (typeof port === 'function') {
      cb = port;
    } else if (port && typeof port === 'object') {
      bindPort = Number(port.port) || 0;
      if (port.address) bindAddr = String(port.address);
      if (typeof address === 'function') cb = address;
    } else {
      bindPort = Number(port) || 0;
      if (typeof address === 'function') {
        cb = address;
      } else if (typeof address === 'string' && address.length > 0) {
        bindAddr = address;
      }
    }

    if (typeof cb === 'function') {
      this.once('listening', cb);
    }

    const res = JSON.parse(__kod_dgram_bind(this._id, bindPort, bindAddr));
    if (!res.ok) {
      const err = new Error(res.error || 'bind failed');
      setTimeout(() => this.emit('error', err), 0);
      return this;
    }

    this._bound = true;
    if (!globalThis.__active_dgram_sockets) globalThis.__active_dgram_sockets = new Map();
    globalThis.__active_dgram_sockets.set(this._id, this);

    setTimeout(() => {
      if (!this._closed) {
        this.emit('listening');
      }
    }, 0);
    return this;
  }

  send(msg, offset, length, port, address, callback) {
    if (this._closed) {
      throw new Error('Socket is closed');
    }

    let payloadBuf;
    let targetPort;
    let targetAddr = '127.0.0.1';
    let cb;

    // Normalize Node.js dgram.send overloads:
    // send(msg, [offset, length,] port [, address] [, callback])
    if (typeof offset === 'number' && typeof length === 'number' && typeof port === 'number') {
      // send(msg, offset, length, port [, address] [, callback])
      const raw = Buffer.isBuffer(msg)
        ? msg
        : (ArrayBuffer.isView(msg) ? Buffer.from(msg.buffer, msg.byteOffset, msg.byteLength) : Buffer.from(String(msg)));
      payloadBuf = raw.slice(offset, offset + length);
      targetPort = port;
      if (typeof address === 'function') {
        cb = address;
      } else {
        if (typeof address === 'string' && address.length > 0) targetAddr = address;
        if (typeof callback === 'function') cb = callback;
      }
    } else {
      // send(msg, port [, address] [, callback])
      if (Array.isArray(msg)) {
        payloadBuf = Buffer.concat(msg.map((m) => (Buffer.isBuffer(m) ? m : Buffer.from(m))));
      } else if (Buffer.isBuffer(msg)) {
        payloadBuf = msg;
      } else if (ArrayBuffer.isView(msg)) {
        payloadBuf = Buffer.from(msg.buffer, msg.byteOffset, msg.byteLength);
      } else {
        payloadBuf = Buffer.from(String(msg), 'utf8');
      }
      targetPort = Number(offset) || 0;
      if (typeof length === 'function') {
        cb = length;
      } else {
        if (typeof length === 'string' && length.length > 0) targetAddr = length;
        if (typeof port === 'function') cb = port;
      }
    }

    const res = JSON.parse(__kod_dgram_send(this._id, payloadBuf.toString('hex'), targetPort, targetAddr));
    if (!res.ok) {
      const err = new Error(res.error || 'send failed');
      if (typeof cb === 'function') {
        setTimeout(() => cb(err), 0);
      } else {
        setTimeout(() => this.emit('error', err), 0);
      }
      return;
    }

    this._bound = true;
    if (!globalThis.__active_dgram_sockets) globalThis.__active_dgram_sockets = new Map();
    globalThis.__active_dgram_sockets.set(this._id, this);

    if (typeof cb === 'function') {
      setTimeout(() => cb(null, res.bytes), 0);
    }
  }

  address() {
    const res = JSON.parse(__kod_dgram_address(this._id));
    if (!res.ok) {
      throw new Error(res.error || 'getsockname failed');
    }
    return {
      address: res.address,
      family: res.family,
      port: res.port,
    };
  }

  close(callback) {
    if (this._closed) {
      if (typeof callback === 'function') {
        setTimeout(callback, 0);
      }
      return this;
    }
    this._closed = true;
    if (globalThis.__active_dgram_sockets) {
      globalThis.__active_dgram_sockets.delete(this._id);
    }
    if (typeof __kod_dgram_close === 'function') {
      __kod_dgram_close(this._id);
    }
    if (typeof callback === 'function') {
      this.once('close', callback);
    }
    setTimeout(() => this.emit('close'), 0);
    return this;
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

function createSocket(typeOrOptions, callback) {
  return new Socket(typeOrOptions, callback);
}

const dgram = {
  Socket,
  createSocket,
};
dgram.default = dgram;

module.exports = dgram;
