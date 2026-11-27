// Standard WebSocket client + WebSocketServer for KodKodJS

const { Buffer } = require('node:buffer');
const { EventEmitter } = require('node:events');

if (!globalThis.__active_ws_sockets) {
  globalThis.__active_ws_sockets = new Map();
}
if (!globalThis.__active_ws_servers) {
  globalThis.__active_ws_servers = new Map();
}

function getWebTarget() {
  return globalThis.EventTarget || EventEmitter;
}

class MessageEvent {
  constructor(type, init = {}) {
    this.type = type;
    this.data = init.data;
    this.origin = init.origin || '';
    this.lastEventId = '';
    this.source = null;
    this.ports = [];
  }
}

class CloseEvent {
  constructor(type, init = {}) {
    this.type = type;
    this.code = init.code !== undefined ? Number(init.code) : 1000;
    this.reason = init.reason !== undefined ? String(init.reason) : '';
    this.wasClean = Boolean(init.wasClean);
  }
}

class WebSocket {
  static CONNECTING = 0;
  static OPEN = 1;
  static CLOSING = 2;
  static CLOSED = 3;

  constructor(url, protocols, _internalSocketId) {
    this.CONNECTING = 0;
    this.OPEN = 1;
    this.CLOSING = 2;
    this.CLOSED = 3;

    this.url = String(url || '');
    this.protocol = Array.isArray(protocols) ? (protocols[0] || '') : (protocols ? String(protocols) : '');
    this.extensions = '';
    this.bufferedAmount = 0;
    this.binaryType = 'blob';

    this.onopen = null;
    this.onmessage = null;
    this.onerror = null;
    this.onclose = null;
    this._listeners = new Map();

    if (_internalSocketId !== undefined) {
      this._id = _internalSocketId;
      this.readyState = WebSocket.OPEN;
      globalThis.__active_ws_sockets.set(this._id, this);
    } else {
      if (!this.url.startsWith('ws://') && !this.url.startsWith('wss://')) {
        throw new SyntaxError(`The URL '${this.url}' is invalid. Expected ws:// or wss://`);
      }
      this.readyState = WebSocket.CONNECTING;
      if (typeof __kod_ws_connect === 'function') {
        this._id = __kod_ws_connect(this.url);
        globalThis.__active_ws_sockets.set(this._id, this);
      } else {
        throw new Error('Native WebSocket client is not available');
      }
    }
  }

  addEventListener(type, listener, options = {}) {
    if (typeof listener !== 'function') return;
    const once = Boolean(options && options.once);
    let list = this._listeners.get(type);
    if (!list) {
      list = [];
      this._listeners.set(type, list);
    }
    if (!list.some((item) => item.listener === listener)) {
      list.push({ listener, once });
    }
  }

  removeEventListener(type, listener) {
    const list = this._listeners.get(type);
    if (!list) return;
    const idx = list.findIndex((item) => item.listener === listener);
    if (idx !== -1) list.splice(idx, 1);
  }

  dispatchEvent(event) {
    if (!event || !event.type) return true;
    const prop = this[`on${event.type}`];
    if (typeof prop === 'function') {
      prop.call(this, event);
    }
    const list = this._listeners.get(event.type);
    if (list && list.length > 0) {
      for (const item of [...list]) {
        if (item.once) {
          this.removeEventListener(event.type, item.listener);
        }
        item.listener.call(this, event);
      }
    }
    return true;
  }

  send(data) {
    if (this.readyState !== WebSocket.OPEN) {
      throw new Error('WebSocket is not open: readyState ' + this.readyState);
    }
    if (typeof __kod_ws_send !== 'function') {
      throw new Error('Native WebSocket send is not available');
    }
    if (typeof data === 'string') {
      __kod_ws_send(this._id, false, data);
    } else if (Buffer.isBuffer(data)) {
      __kod_ws_send(this._id, true, data.toString('hex'));
    } else if (data instanceof ArrayBuffer) {
      __kod_ws_send(this._id, true, Buffer.from(new Uint8Array(data)).toString('hex'));
    } else if (ArrayBuffer.isView(data)) {
      __kod_ws_send(this._id, true, Buffer.from(data.buffer, data.byteOffset, data.byteLength).toString('hex'));
    } else if (typeof globalThis.Blob !== 'undefined' && data instanceof globalThis.Blob) {
      __kod_ws_send(this._id, true, Buffer.from(data._bytes).toString('hex'));
    } else {
      __kod_ws_send(this._id, false, String(data));
    }
  }

  close(code, reason = '') {
    if (this.readyState === WebSocket.CLOSING || this.readyState === WebSocket.CLOSED) {
      return;
    }
    this.readyState = WebSocket.CLOSING;
    if (typeof __kod_ws_close === 'function') {
      __kod_ws_close(this._id, code !== undefined ? Number(code) : -1, String(reason));
    }
  }

  _handleOpen(protocol) {
    if (protocol) this.protocol = protocol;
    this.readyState = WebSocket.OPEN;
    this.dispatchEvent({ type: 'open', target: this });
  }

  _handleMessage(isBinary, data) {
    let payload = data;
    if (isBinary) {
      const buf = Buffer.from(data, 'hex');
      if (this.binaryType === 'arraybuffer') {
        const ab = new ArrayBuffer(buf.length);
        new Uint8Array(ab).set(buf);
        payload = ab;
      } else if (typeof globalThis.Blob !== 'undefined') {
        payload = new globalThis.Blob([buf]);
      } else {
        payload = buf;
      }
    }
    this.dispatchEvent(new MessageEvent('message', { data: payload, origin: this.url }));
  }

  _handleError(errMsg) {
    const ev = { type: 'error', message: errMsg, error: new Error(errMsg), target: this };
    this.dispatchEvent(ev);
  }

  _handleClose(code, reason, wasClean) {
    this.readyState = WebSocket.CLOSED;
    globalThis.__active_ws_sockets.delete(this._id);
    this.dispatchEvent(new CloseEvent('close', { code, reason, wasClean }));
  }
}

class WebSocketServer extends EventEmitter {
  constructor(options = {}, callback) {
    super();
    const port = options.port !== undefined ? Number(options.port) : 0;
    const host = options.host || '127.0.0.1';
    this._closed = false;
    this._clients = new Set();

    if (typeof callback === 'function') {
      this.once('listening', callback);
    }

    if (typeof __kod_ws_server_start !== 'function') {
      throw new Error('Native WebSocketServer is not available');
    }

    const resJson = __kod_ws_server_start(port, host);
    const res = JSON.parse(resJson);
    if (!res.ok) {
      throw new Error(res.error || 'Failed to start WebSocketServer');
    }
    this._serverId = res.server_id;
    this._port = res.port;
    this._host = host;
    globalThis.__active_ws_servers.set(this._serverId, this);

    setImmediate(() => {
      if (!this._closed) {
        this.emit('listening');
      }
    });
  }

  address() {
    return {
      address: this._host,
      family: 'IPv4',
      port: this._port
    };
  }

  get clients() {
    return this._clients;
  }

  _handleConnection(socketId, remoteAddr) {
    const ws = new WebSocket(`ws://${remoteAddr}`, undefined, socketId);
    this._clients.add(ws);
    ws.addEventListener('close', () => {
      this._clients.delete(ws);
    });
    this.emit('connection', ws, { remoteAddress: remoteAddr });
  }

  close(callback) {
    if (this._closed) {
      if (typeof callback === 'function') setImmediate(callback);
      return;
    }
    this._closed = true;
    globalThis.__active_ws_servers.delete(this._serverId);
    for (const client of this._clients) {
      client.close(1001, 'Server closing');
    }
    if (typeof __kod_ws_server_close === 'function') {
      __kod_ws_server_close(this._serverId);
    }
    this.emit('close');
    if (typeof callback === 'function') {
      setImmediate(callback);
    }
  }
}

module.exports = {
  WebSocket,
  WebSocketServer,
  MessageEvent,
  CloseEvent
};
