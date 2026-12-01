// Built-in node:tls implementation for KodKodJS
const EventEmitter = require('events');
const { Buffer } = require('node:buffer');

function pemToString(val) {
  if (typeof val === 'string') return val;
  if (Buffer.isBuffer(val) || val instanceof Uint8Array) {
    return Buffer.from(val).toString('utf8');
  }
  return '';
}

class TLSSocket extends EventEmitter {
  constructor(options = {}) {
    super();
    this.socketId = options.socketId || null;
    this.remoteAddress = options.remoteAddress || '127.0.0.1';
    this.remotePort = options.remotePort || 0;
    this.encrypted = true;
    this.authorized = options.authorized !== undefined ? Boolean(options.authorized) : false;
    this.bytesRead = 0;
    this.bytesWritten = 0;
    this.connecting = false;
    this.destroyed = false;
    this._encoding = null;

    if (this.socketId !== null) {
      if (!globalThis.__active_tls_sockets) globalThis.__active_tls_sockets = new Map();
      globalThis.__active_tls_sockets.set(this.socketId, this);
    }
  }

  setEncoding(encoding) {
    this._encoding = encoding || null;
    return this;
  }

  connect(portOrOptions, hostOrCb, optionsOrCb, callback) {
    let opts = {};
    let cb = callback;

    if (typeof portOrOptions === 'object' && portOrOptions !== null) {
      opts = Object.assign({}, portOrOptions);
      if (typeof hostOrCb === 'function') cb = hostOrCb;
    } else {
      opts.port = Number(portOrOptions) || 443;
      if (typeof hostOrCb === 'function') {
        cb = hostOrCb;
        opts.host = '127.0.0.1';
      } else if (typeof hostOrCb === 'string') {
        opts.host = hostOrCb;
        if (typeof optionsOrCb === 'function') {
          cb = optionsOrCb;
        } else if (typeof optionsOrCb === 'object' && optionsOrCb !== null) {
          Object.assign(opts, optionsOrCb);
        }
      } else if (typeof hostOrCb === 'object' && hostOrCb !== null) {
        Object.assign(opts, hostOrCb);
        if (typeof optionsOrCb === 'function') cb = optionsOrCb;
      } else {
        opts.host = '127.0.0.1';
      }
    }

    const host = opts.host || opts.hostname || '127.0.0.1';
    const port = Number(opts.port) || 443;
    this.remoteAddress = host;
    this.remotePort = port;
    this.connecting = true;

    if (typeof cb === 'function') {
      this.once('secureConnect', cb);
    }

    let caPem;
    if (opts.ca !== undefined && opts.ca !== null) {
      if (Array.isArray(opts.ca)) {
        caPem = opts.ca.map(pemToString).filter(Boolean).join('\n');
      } else {
        caPem = pemToString(opts.ca);
      }
    }

    const nativeOpts = {
      rejectUnauthorized: opts.rejectUnauthorized !== false,
      servername: opts.servername || host,
      ca: caPem || undefined
    };

    if (typeof __kod_tls_connect === 'function') {
      const id = __kod_tls_connect(host, port, JSON.stringify(nativeOpts));
      this.socketId = id;
      if (!globalThis.__active_tls_sockets) globalThis.__active_tls_sockets = new Map();
      globalThis.__active_tls_sockets.set(id, this);
    }

    return this;
  }

  write(data, encoding, callback) {
    if (typeof encoding === 'function') {
      callback = encoding;
      encoding = 'utf8';
    }

    let hex = '';
    if (typeof data === 'string') {
      hex = Buffer.from(data, encoding || 'utf8').toString('hex');
    } else if (Buffer.isBuffer(data) || data instanceof Uint8Array) {
      hex = Buffer.from(data).toString('hex');
    }

    let ok = true;
    if (hex.length > 0 && this.socketId !== null && typeof __kod_tls_write === 'function') {
      ok = __kod_tls_write(this.socketId, hex);
      this.bytesWritten += hex.length / 2;
    }

    if (typeof callback === 'function') {
      setTimeout(callback, 0);
    }
    return ok;
  }

  end(data, encoding, callback) {
    if (typeof data === 'function') {
      callback = data;
      data = null;
    } else if (typeof encoding === 'function') {
      callback = encoding;
      encoding = null;
    }

    if (data !== null && data !== undefined) {
      this.write(data, encoding);
    }

    if (this.socketId !== null && typeof __kod_tls_close === 'function') {
      __kod_tls_close(this.socketId);
    }

    if (typeof callback === 'function') {
      this.once('close', callback);
    }

    return this;
  }

  destroy(exception) {
    if (this.destroyed) return this;
    this.destroyed = true;

    if (this.socketId !== null) {
      if (typeof __kod_tls_close === 'function') {
        __kod_tls_close(this.socketId);
      }
      if (globalThis.__active_tls_sockets) {
        globalThis.__active_tls_sockets.delete(this.socketId);
      }
    }

    if (exception) {
      this.emit('error', exception);
    }
    this.emit('close');
    return this;
  }
}

class Server extends EventEmitter {
  constructor(options, secureConnectionListener) {
    super();
    if (typeof options === 'function') {
      secureConnectionListener = options;
      options = {};
    }
    this.options = options || {};
    if (typeof secureConnectionListener === 'function') {
      this.on('secureConnection', secureConnectionListener);
    }
    this.serverId = null;
    this.listening = false;
  }

  listen(port, host = '0.0.0.0', callback) {
    if (typeof host === 'function') {
      callback = host;
      host = '0.0.0.0';
    }
    const p = Number(port) || 0;
    const certPem = pemToString(this.options.cert);
    const keyPem = pemToString(this.options.key);

    const sId = typeof __kod_tls_server_listen === 'function'
      ? __kod_tls_server_listen(p, host, certPem, keyPem)
      : -1;

    if (sId < 0) {
      const err = new Error(`Failed to bind TLS server on ${host}:${p}`);
      this.emit('error', err);
      return this;
    }

    this.serverId = sId;
    this.listening = true;

    if (!globalThis.__active_tls_servers) globalThis.__active_tls_servers = new Map();
    globalThis.__active_tls_servers.set(sId, this);

    if (typeof callback === 'function') {
      setTimeout(callback, 0);
    }
    this.emit('listening');
    return this;
  }

  close(callback) {
    if (this.listening && this.serverId !== null) {
      if (typeof __kod_tls_server_close === 'function') {
        __kod_tls_server_close(this.serverId);
      }
      if (globalThis.__active_tls_servers) {
        globalThis.__active_tls_servers.delete(this.serverId);
      }
      this.listening = false;
      this.serverId = null;

      if (typeof callback === 'function') {
        setTimeout(callback, 0);
      }
      this.emit('close');
    }
    return this;
  }
}

function createServer(options, secureConnectionListener) {
  return new Server(options, secureConnectionListener);
}

function connect(portOrOptions, hostOrCb, optionsOrCb, callback) {
  const socket = new TLSSocket();
  return socket.connect(portOrOptions, hostOrCb, optionsOrCb, callback);
}

const rootCertificates = [];

const tls = {
  TLSSocket,
  Server,
  connect,
  createServer,
  rootCertificates,
  default: {
    TLSSocket,
    Server,
    connect,
    createServer,
    rootCertificates
  }
};

module.exports = tls;
