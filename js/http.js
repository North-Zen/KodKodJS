// Built-in node:http implementation for KodKodJS
const EventEmitter = require('events');
const { Readable } = require('stream');

const HTTP_TOKEN_RE = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
const INVALID_HEADER_VALUE_RE = /[\x00-\x08\x0a-\x1f\x7f]/;
const INVALID_TARGET_CHAR_RE = /[\x00-\x20\x7f]/;

function makeInvalidCharError(message) {
  const err = new TypeError(message);
  err.code = 'ERR_INVALID_CHAR';
  return err;
}

function validateHeaderName(name) {
  const s = String(name);
  if (!HTTP_TOKEN_RE.test(s)) {
    throw makeInvalidCharError(`Header name must be a valid HTTP token ["${s}"]`);
  }
  return s;
}

function validateHeaderValue(name, value) {
  const s = String(value);
  if (INVALID_HEADER_VALUE_RE.test(s)) {
    throw makeInvalidCharError(`Invalid character in header content ["${name}"]`);
  }
  return s;
}

function validateMethod(method) {
  const s = String(method);
  if (!HTTP_TOKEN_RE.test(s)) {
    throw makeInvalidCharError(`Method must be a valid HTTP token ["${s}"]`);
  }
  return s;
}

function validateRequestTarget(target) {
  const s = String(target);
  if (!s || INVALID_TARGET_CHAR_RE.test(s)) {
    throw makeInvalidCharError('Request path contains unescaped characters');
  }
  return s;
}

function createSocket(data = {}) {
  const socket = new EventEmitter();
  socket.readable = true;
  socket.writable = true;
  socket.remoteAddress = data.remote_addr !== undefined && data.remote_addr !== null
    ? data.remote_addr
    : (data.remoteAddress !== undefined ? data.remoteAddress : undefined);
  socket.remotePort = data.remote_port !== undefined && data.remote_port !== null
    ? data.remote_port
    : (data.remotePort !== undefined ? data.remotePort : undefined);
  socket.remoteFamily = data.remote_family !== undefined && data.remote_family !== null
    ? data.remote_family
    : (data.remoteFamily !== undefined ? data.remoteFamily : undefined);
  socket.encrypted = false;
  socket.destroy = () => {};
  socket.setTimeout = () => {};
  return socket;
}

class IncomingMessage extends Readable {
  constructor(data = {}) {
    super();
    this.httpVersion = data.httpVersion || '1.1';
    this.method = data.method || 'GET';
    this.url = data.url || '/';
    this.headers = data.headers || {};
    this.rawHeaders = [];
    for (const [k, v] of Object.entries(this.headers)) {
      this.rawHeaders.push(k, v);
    }
    this.statusCode = data.statusCode || null;
    this.statusMessage = data.statusMessage || null;
    this.complete = false;
    this.aborted = false;
    this.upgrade = false;
    this.socket = data.socket || createSocket();
  }
}

class ServerResponse extends EventEmitter {
  constructor(reqId, socket) {
    super();
    this.reqId = reqId;
    this.statusCode = 200;
    this.statusMessage = 'OK';
    this._headers = {};
    this.headersSent = false;
    this.writable = true;
    this.writableEnded = false;
    this.writableFinished = false;
    this.finished = false;
    this.socket = socket || createSocket();
    this._bodyChunks = [];
  }

  setHeader(name, value) {
    const validName = validateHeaderName(name);
    const validValue = validateHeaderValue(validName, value);
    this._headers[validName.toLowerCase()] = validValue;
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
    this.writableEnded = true;
    this.writableFinished = true;
    this.finished = true;

    if (data !== null && data !== undefined) {
      this._bodyChunks.push(data);
    }

    let finalBody = '';
    if (this._bodyChunks.length > 0) {
      finalBody = this._bodyChunks
        .map(c => {
          if (typeof c === 'string') return c;
          if (typeof Buffer !== 'undefined' && Buffer.isBuffer(c)) return c.toString('utf8');
          return String(c);
        })
        .join('');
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
    const socket = createSocket(data);
    const req = new IncomingMessage(Object.assign({}, data, { socket }));
    const res = new ServerResponse(data.id, socket);

    const schedule = typeof setImmediate === 'function'
      ? setImmediate
      : (fn) => setTimeout(fn, 0);

    try {
      this.emit('request', req, res);
      schedule(() => {
        if (data.body) {
          req.push(typeof Buffer !== 'undefined' ? Buffer.from(data.body) : data.body);
        }
        req.complete = true;
        req.push(null);
      });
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

// ==========================================
// Client Requests: fetch, http.request, http.get
// ==========================================

let __client_req_id = 0;
if (!globalThis.__pending_client_requests) {
  globalThis.__pending_client_requests = new Map();
}

globalThis.__kod_dispatch_client_response = function(item) {
  const handler = globalThis.__pending_client_requests.get(item.id);
  if (handler) {
    globalThis.__pending_client_requests.delete(item.id);
    if (item.error) {
      handler.reject(new Error(item.error));
    } else {
      handler.resolve(item);
    }
  }
};

globalThis.fetch = function(input, options = {}) {
  return new Promise((resolve, reject) => {
    const isReq = typeof globalThis.Request === 'function' && input instanceof globalThis.Request;
    const url = isReq ? input.url : String(input);
    const method = (options.method || (isReq ? input.method : 'GET')).toUpperCase();
    const signal = options.signal !== undefined ? options.signal : (isReq ? input.signal : null);

    if (signal && signal.aborted) {
      const reason = signal.reason !== undefined
        ? signal.reason
        : new (globalThis.DOMException || Error)('The operation was aborted.', 'AbortError');
      reject(reason);
      return;
    }

    let rawHeaders = {};
    const hdrs = options.headers !== undefined ? options.headers : (isReq ? input.headers : null);
    if (hdrs) {
      if (typeof globalThis.Headers === 'function' && hdrs instanceof globalThis.Headers) {
        rawHeaders = hdrs.raw();
      } else if (typeof hdrs.entries === 'function') {
        for (const [k, v] of hdrs.entries()) rawHeaders[k] = v;
      } else {
        rawHeaders = Object.assign({}, hdrs);
      }
    }

    let body = '';
    const rawBody = options.body !== undefined ? options.body : (isReq ? input._bodyBuffer : null);
    if (rawBody !== null && rawBody !== undefined) {
      if (typeof Buffer !== 'undefined' && Buffer.isBuffer(rawBody)) {
        body = rawBody.toString('utf8');
      } else if (rawBody instanceof Uint8Array) {
        body = new TextDecoder().decode(rawBody);
      } else {
        body = String(rawBody);
      }
    }

    const id = ++__client_req_id;
    let settled = false;

    const onAbort = () => {
      if (settled) return;
      settled = true;
      globalThis.__pending_client_requests.delete(id);
      const reason = signal.reason !== undefined
        ? signal.reason
        : new (globalThis.DOMException || Error)('The operation was aborted.', 'AbortError');
      reject(reason);
    };

    if (signal && typeof signal.addEventListener === 'function') {
      signal.addEventListener('abort', onAbort, { once: true });
    }

    globalThis.__pending_client_requests.set(id, {
      resolve: (data) => {
        if (settled) return;
        settled = true;
        if (signal && typeof signal.removeEventListener === 'function') {
          signal.removeEventListener('abort', onAbort);
        }
        if (typeof globalThis.Response === 'function') {
          resolve(new globalThis.Response(data.body, {
            status: data.status,
            statusText: data.status_text,
            headers: data.headers,
            url
          }));
        } else {
          resolve({
            status: data.status,
            statusText: data.status_text,
            ok: data.status >= 200 && data.status < 300,
            headers: {
              get: (name) => data.headers[name.toLowerCase()] || null,
              raw: () => Object.assign({}, data.headers)
            },
            text: () => Promise.resolve(data.body),
            json: () => {
              try {
                return Promise.resolve(JSON.parse(data.body));
              } catch (e) {
                return Promise.reject(e);
              }
            }
          });
        }
      },
      reject: (err) => {
        if (settled) return;
        settled = true;
        if (signal && typeof signal.removeEventListener === 'function') {
          signal.removeEventListener('abort', onAbort);
        }
        reject(err);
      }
    });

    const rejectUnauthorized = options.rejectUnauthorized !== false;
    try {
      validateMethod(method);
      validateRequestTarget(url);
      for (const [k, v] of Object.entries(rawHeaders)) {
        validateHeaderName(k);
        validateHeaderValue(k, v);
      }
    } catch (err) {
      settled = true;
      globalThis.__pending_client_requests.delete(id);
      reject(err);
      return;
    }
    if (typeof __kod_http_client_request === 'function') {
      __kod_http_client_request(id, method, url, JSON.stringify(rawHeaders), body, rejectUnauthorized);
    } else {
      settled = true;
      globalThis.__pending_client_requests.delete(id);
      reject(new Error('Native HTTP client is not available'));
    }
  });
};

class ClientRequest extends EventEmitter {
  constructor(url, options, callback) {
    super();
    this.url = typeof url === 'string' ? url : (options.url || `http://${options.host || 'localhost'}:${options.port || 80}${options.path || '/'}`);
    this.options = typeof url === 'object' ? url : (options || {});
    this.method = validateMethod((this.options.method || 'GET').toUpperCase());
    validateRequestTarget(this.url);
    this.headers = this.options.headers || {};
    for (const [k, v] of Object.entries(this.headers)) {
      validateHeaderName(k);
      validateHeaderValue(k, v);
    }
    this.body = '';

    if (typeof callback === 'function') {
      this.on('response', callback);
    }
  }

  write(chunk) {
    if (chunk) this.body += chunk;
    return true;
  }

  end(chunk) {
    if (chunk) this.body += chunk;

    globalThis.fetch(this.url, {
      method: this.method,
      headers: this.headers,
      body: this.body || undefined
    })
      .then(res => {
        const im = new IncomingMessage({
          method: this.method,
          url: this.url,
          headers: res.headers.raw(),
          statusCode: res.status,
          statusMessage: res.statusText
        });

        this.emit('response', im);

        res.text().then(text => {
          if (text) {
            im.push(typeof Buffer !== 'undefined' ? Buffer.from(text) : text);
          }
          im.complete = true;
          im.push(null);
        });
      })
      .catch(err => {
        this.emit('error', err);
      });

    return this;
  }
}

function request(url, options, callback) {
  if (typeof options === 'function') {
    callback = options;
    options = {};
  }
  return new ClientRequest(url, options, callback);
}

function get(url, options, callback) {
  const req = request(url, options, callback);
  req.end();
  return req;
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
  500: 'Internal Server Error',
  503: 'Service Unavailable'
};

const METHODS = [
  'ACL', 'BIND', 'CHECKOUT', 'CONNECT', 'COPY', 'DELETE', 'GET', 'HEAD',
  'LINK', 'LOCK', 'M-SEARCH', 'MERGE', 'MKACTIVITY', 'MKCALENDAR', 'MKCOL',
  'MOVE', 'NOTIFY', 'OPTIONS', 'PATCH', 'POST', 'PROPFIND', 'PROPPATCH',
  'PURGE', 'PUT', 'REBIND', 'REPORT', 'SEARCH', 'SOURCE', 'SUBSCRIBE',
  'TRACE', 'UNBIND', 'UNLINK', 'UNLOCK', 'UNSUBSCRIBE'
];

const http = {
  Server,
  createServer,
  IncomingMessage,
  ServerResponse,
  ClientRequest,
  request,
  get,
  METHODS,
  STATUS_CODES,
  default: {
    Server,
    createServer,
    IncomingMessage,
    ServerResponse,
    ClientRequest,
    request,
    get,
    METHODS,
    STATUS_CODES
  }
};

module.exports = http;
