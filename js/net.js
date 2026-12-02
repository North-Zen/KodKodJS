// Built-in node:net implementation for KodKodJS
const EventEmitter = require('events');
const { Buffer } = require('node:buffer');

class Socket extends EventEmitter {
  constructor(options = {}) {
    super();
    this.socketId = options.socketId || null;
    this.remoteAddress = options.remoteAddress || '127.0.0.1';
    this.remotePort = options.remotePort || 0;
    this.bytesRead = 0;
    this.bytesWritten = 0;
    this.connecting = false;
    this.destroyed = false;

    if (this.socketId !== null) {
      if (!globalThis.__active_net_sockets) globalThis.__active_net_sockets = new Map();
      globalThis.__active_net_sockets.set(this.socketId, this);
    }
  }

  connect(port, host = '127.0.0.1', callback) {
    if (typeof host === 'function') {
      callback = host;
      host = '127.0.0.1';
    }
    const p = Number(port) || 0;
    this.remoteAddress = host;
    this.remotePort = p;
    this.connecting = true;

    if (typeof callback === 'function') {
      this.once('connect', callback);
    }

    if (typeof __kod_net_connect === 'function') {
      const id = __kod_net_connect(p, host);
      this.socketId = id;
      if (!globalThis.__active_net_sockets) globalThis.__active_net_sockets = new Map();
      globalThis.__active_net_sockets.set(id, this);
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
    if (hex.length > 0 && this.socketId !== null && typeof __kod_net_write === 'function') {
      ok = __kod_net_write(this.socketId, hex);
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

    if (this.socketId !== null && typeof __kod_net_close === 'function') {
      __kod_net_close(this.socketId);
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
      if (typeof __kod_net_close === 'function') {
        __kod_net_close(this.socketId);
      }
      if (globalThis.__active_net_sockets) {
        globalThis.__active_net_sockets.delete(this.socketId);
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
  constructor(options, connectionListener) {
    super();
    if (typeof options === 'function') {
      connectionListener = options;
      options = {};
    }
    if (typeof connectionListener === 'function') {
      this.on('connection', connectionListener);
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
    const sId = typeof __kod_net_server_listen === 'function' ? __kod_net_server_listen(p, host) : -1;
    if (sId < 0) {
      const err = new Error(`Failed to bind TCP server on ${host}:${p}`);
      this.emit('error', err);
      return this;
    }

    this.serverId = sId;
    this.listening = true;
    this._address = typeof __kod_net_server_address === 'function'
      ? JSON.parse(__kod_net_server_address(sId) || 'null')
      : { address: host, family: 'IPv4', port: p };

    if (!globalThis.__active_net_servers) globalThis.__active_net_servers = new Map();
    globalThis.__active_net_servers.set(sId, this);

    if (typeof callback === 'function') {
      setTimeout(callback, 0);
    }
    this.emit('listening');
    return this;
  }

  address() {
    return this.listening ? (this._address || null) : null;
  }

  close(callback) {
    if (this.listening && this.serverId !== null) {
      if (typeof __kod_net_server_close === 'function') {
        __kod_net_server_close(this.serverId);
      }
      if (globalThis.__active_net_servers) {
        globalThis.__active_net_servers.delete(this.serverId);
      }
      this.listening = false;
      this.serverId = null;
      this._address = null;

      if (typeof callback === 'function') {
        setTimeout(callback, 0);
      }
      this.emit('close');
    }
    return this;
  }
}

function createServer(options, connectionListener) {
  return new Server(options, connectionListener);
}

function createConnection(port, host, callback) {
  const socket = new Socket();
  return socket.connect(port, host, callback);
}

function isIP(input) {
  if (typeof input !== 'string') return 0;
  if (/^(\d{1,3}\.){3}\d{1,3}$/.test(input)) return 4;
  if (/^[0-9a-fA-F:]+$/.test(input) && input.includes(':')) return 6;
  return 0;
}

function isIPv4(input) {
  return isIP(input) === 4;
}

function isIPv6(input) {
  return isIP(input) === 6;
}

const net = {
  Socket,
  Server,
  createServer,
  createConnection,
  connect: createConnection,
  isIP,
  isIPv4,
  isIPv6,
  default: {
    Socket,
    Server,
    createServer,
    createConnection,
    connect: createConnection,
    isIP,
    isIPv4,
    isIPv6
  }
};

module.exports = net;
