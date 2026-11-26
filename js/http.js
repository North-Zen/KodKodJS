// Built-in node:http implementation for KodKodJS
const EventEmitter = require('events');

class IncomingMessage extends EventEmitter {
  constructor(data) {
    super();
    this.method = data.method || 'GET';
    this.url = data.url || '/';
    this.headers = data.headers || {};
    this.rawHeaders = [];
    for (const [k, v] of Object.entries(this.headers)) {
      this.rawHeaders.push(k, v);
    }
    this.statusCode = null;
    this.statusMessage = null;
    this.complete = true;
    this.socket = {
      remoteAddress: '127.0.0.1',
      remotePort: 0,
      encrypted: false,
      destroy: () => {}
    };
  }
}

class ServerResponse extends EventEmitter {
  constructor(reqId) {
    super();
    this.reqId = reqId;
    this.statusCode = 200;
    this.statusMessage = 'OK';
    this._headers = {};
    this.headersSent = false;
    this._bodyChunks = [];
  }

  setHeader(name, value) {
    this._headers[name.toLowerCase()] = String(value);
    return this;
  }

  getHeader(name) {
    return this._headers[name.toLowerCase()];
  }

  getHeaders() {
    return Object.assign({}, this._headers);
  }

  hasHeader(name) {
    return Object.prototype.hasOwnProperty.call(this._headers, name.toLowerCase());
  }

  removeHeader(name) {
    delete this._headers[name.toLowerCase()];
  }

  writeHead(statusCode, statusMessage, headers) {
    if (typeof statusMessage === 'object' && headers === undefined) {
      headers = statusMessage;
      statusMessage = undefined;
    }
    this.statusCode = statusCode;
    if (statusMessage) {
      this.statusMessage = statusMessage;
    }
    if (headers) {
      for (const [k, v] of Object.entries(headers)) {
        this.setHeader(k, v);
      }
    }
    return this;
  }

  write(chunk, encoding) {
    if (chunk !== null && chunk !== undefined) {
      this._bodyChunks.push(chunk);
    }
    return true;
  }

  end(data, encoding, callback) {
    if (typeof data === 'function') {
      callback = data;
      data = null;
    } else if (typeof encoding === 'function') {
      callback = encoding;
      encoding = null;
    }

    if (this.headersSent) return this;
    this.headersSent = true;

    if (data !== null && data !== undefined) {
      this._bodyChunks.push(data);
    }

    let finalBody = '';
    if (this._bodyChunks.length > 0) {
      finalBody = this._bodyChunks.map(c => {
        if (typeof c === 'string') return c;
        if (typeof Buffer !== 'undefined' && Buffer.isBuffer(c)) return c.toString('utf8');
        return String(c);
      }).join('');
    }

    if (typeof __kod_http_respond === 'function') {
      __kod_http_respond(
        this.reqId,
        this.statusCode,
        JSON.stringify(this._headers),
        finalBody
      );
    }

    if (typeof callback === 'function') {
      callback();
    }
    this.emit('finish');
    return this;
  }
}

class Server extends EventEmitter {
  constructor(requestListener) {
    super();
    if (typeof requestListener === 'function') {
      this.on('request', requestListener);
    }
    this.serverId = null;
    this.listening = false;
  }

  listen(port, host = '0.0.0.0', callback) {
    if (typeof host === 'function') {
      callback = host;
      host = '0.0.0.0';
    }
    const p = Number(port) || 3000;
    const serverId = typeof __kod_http_listen === 'function' ? __kod_http_listen(p, host) : -1;
    if (serverId < 0) {
      const err = new Error(`Failed to bind HTTP server on ${host}:${p}`);
      this.emit('error', err);
      return this;
    }

    this.serverId = serverId;
    this.listening = true;

    if (typeof globalThis.__kod_register_http_server === 'function') {
      globalThis.__kod_register_http_server(serverId, this);
    }

    if (typeof callback === 'function') {
      setTimeout(callback, 0);
    }
    this.emit('listening');
    return this;
  }

  _handleRequest(data) {
    const req = new IncomingMessage(data);
    const res = new ServerResponse(data.id);

    try {
      this.emit('request', req, res);
      if (data.body) {
        req.emit('data', typeof Buffer !== 'undefined' ? Buffer.from(data.body) : data.body);
      }
      req.emit('end');
    } catch (err) {
      console.error('Unhandled error in HTTP request listener:', err);
      if (!res.headersSent) {
        res.writeHead(500, { 'Content-Type': 'text/plain' });
        res.end('Internal Server Error');
      }
    }
  }

  close(callback) {
    if (this.listening && this.serverId !== null) {
      if (typeof __kod_http_close === 'function') {
        __kod_http_close(this.serverId);
      }
      if (typeof globalThis.__kod_unregister_http_server === 'function') {
        globalThis.__kod_unregister_http_server(this.serverId);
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

function createServer(requestListener) {
  return new Server(requestListener);
}

const STATUS_CODES = {
  200: 'OK',
  201: 'Created',
  202: 'Accepted',
  204: 'No Content',
  301: 'Moved Permanently',
  302: 'Found',
  304: 'Not Modified',
  400: 'Bad Request',
  401: 'Unauthorized',
  403: 'Forbidden',
  404: 'Not Found',
  405: 'Method Not Allowed',
  500: 'Internal Server Error'
};

const http = {
  Server,
  createServer,
  IncomingMessage,
  ServerResponse,
  STATUS_CODES,
  default: { Server, createServer, IncomingMessage, ServerResponse, STATUS_CODES }
};

module.exports = http;
