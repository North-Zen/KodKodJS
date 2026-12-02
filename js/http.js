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

function releaseActiveHttpRequest(reqId) {
  if (!globalThis.__kod_active_http_requests || reqId === undefined) return;
  const entry = globalThis.__kod_active_http_requests.get(reqId);
  if (!entry) return;
  globalThis.__kod_active_http_requests.delete(reqId);
  if (entry.server && typeof entry.server._onRequestFinished === 'function') {
    entry.server._onRequestFinished();
  }
}

function createSocket(data = {}) {
  const socket = new EventEmitter();
  socket.readable = true;
  socket.writable = true;
  socket.destroyed = false;
  socket._destroyed = false;
  socket._timer = null;
  socket._reqId = data.id;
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
  socket._clearTimer = () => {
    if (socket._timer !== null) {
      clearTimeout(socket._timer);
      socket._timer = null;
    }
  };
  socket.destroy = (err) => {
    if (socket._destroyed) return socket;
    socket._destroyed = true;
    socket.destroyed = true;
    socket.readable = false;
    socket.writable = false;
    socket._clearTimer();
    if (socket._reqId !== undefined && typeof __kod_http_destroy === 'function') {
      __kod_http_destroy(socket._reqId);
    }
    releaseActiveHttpRequest(socket._reqId);
    if (err) {
      socket.emit('error', err);
    }
    socket.emit('close', Boolean(err));
    return socket;
  };
  socket.setTimeout = (msecs, callback) => {
    socket._clearTimer();
    if (typeof callback === 'function') {
      socket.once('timeout', callback);
    }
    const ms = Number(msecs);
    if (Number.isFinite(ms) && ms > 0) {
      socket._timer = setTimeout(() => {
        socket._timer = null;
        if (!socket._destroyed) {
          socket.emit('timeout');
        }
      }, ms);
    }
    return socket;
  };
  return socket;
}

class IncomingMessage extends Readable {
  constructor(data = {}) {
    super();
    this.httpVersion = data.httpVersion || '1.1';
    this.method = data.method || 'GET';
    this.url = data.url || '/';
    this.headers = {};
    this.rawHeaders = [];
    if (Array.isArray(data.headers)) {
      for (const pair of data.headers) {
        if (!Array.isArray(pair) || pair.length < 2) continue;
        const origKey = String(pair[0]);
        const lowerKey = origKey.toLowerCase();
        const val = String(pair[1]);
        this.rawHeaders.push(origKey, val);
        if (lowerKey === 'set-cookie') {
          if (Array.isArray(this.headers[lowerKey])) {
            this.headers[lowerKey].push(val);
          } else {
            this.headers[lowerKey] = [val];
          }
        } else if (Object.prototype.hasOwnProperty.call(this.headers, lowerKey)) {
          this.headers[lowerKey] = `${this.headers[lowerKey]}, ${val}`;
        } else {
          this.headers[lowerKey] = val;
        }
      }
    } else if (data.headers && typeof data.headers === 'object') {
      for (const [k, v] of Object.entries(data.headers)) {
        const lowerKey = k.toLowerCase();
        if (Array.isArray(v)) {
          for (const item of v) {
            this.rawHeaders.push(k, String(item));
          }
          this.headers[lowerKey] = v.map(String);
        } else {
          const val = String(v);
          this.rawHeaders.push(k, val);
          this.headers[lowerKey] = lowerKey === 'set-cookie' ? [val] : val;
        }
      }
    }
    this.statusCode = data.statusCode || null;
    this.statusMessage = data.statusMessage || null;
    this.complete = false;
    this.aborted = false;
    this.upgrade = false;
    this.socket = data.socket || createSocket(data);
  }
}

class ServerResponse extends EventEmitter {
  constructor(reqId, socket) {
    super();
    this.reqId = reqId;
    this.statusCode = 200;
    this.statusMessage = undefined;
    this._headers = {};
    this._headerNames = {};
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
    const lower = validName.toLowerCase();
    this._headerNames[lower] = validName;
    if (Array.isArray(value)) {
      this._headers[lower] = value.map(v => validateHeaderValue(validName, v));
    } else {
      this._headers[lower] = validateHeaderValue(validName, value);
    }
    return this;
  }

  appendHeader(name, value) {
    const validName = validateHeaderName(name);
    const lower = validName.toLowerCase();
    const existing = this._headers[lower];
    const extra = Array.isArray(value)
      ? value.map(v => validateHeaderValue(validName, v))
      : [validateHeaderValue(validName, value)];
    this._headerNames[lower] = this._headerNames[lower] || validName;
    if (existing === undefined) {
      this._headers[lower] = Array.isArray(value) ? extra : extra[0];
    } else if (Array.isArray(existing)) {
      this._headers[lower] = existing.concat(extra);
    } else {
      this._headers[lower] = [existing, ...extra];
    }
    return this;
  }

  getHeader(name) {
    return this._headers[String(name).toLowerCase()];
  }

  getHeaders() {
    const out = {};
    for (const [k, v] of Object.entries(this._headers)) {
      out[k] = Array.isArray(v) ? v.slice() : v;
    }
    return out;
  }

  hasHeader(name) {
    return Object.prototype.hasOwnProperty.call(this._headers, String(name).toLowerCase());
  }

  removeHeader(name) {
    const lower = String(name).toLowerCase();
    delete this._headers[lower];
    delete this._headerNames[lower];
  }

  writeHead(statusCode, statusMessage, headers) {
    if (typeof statusMessage === 'object' && headers === undefined) {
      headers = statusMessage;
      statusMessage = undefined;
    }
    this.statusCode = Number(statusCode) || 200;
    if (statusMessage !== undefined) {
      this.statusMessage = String(statusMessage);
    }
    if (headers) {
      for (const [k, v] of Object.entries(headers)) {
        this.setHeader(k, v);
      }
    }
    return this;
  }

  _normalizeChunk(chunk, encoding) {
    if (typeof Buffer !== 'undefined' && Buffer.isBuffer(chunk)) {
      return chunk;
    }
    if (chunk instanceof Uint8Array) {
      return typeof Buffer !== 'undefined'
        ? Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength)
        : chunk;
    }
    if (ArrayBuffer.isView(chunk)) {
      return typeof Buffer !== 'undefined'
        ? Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength)
        : new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    }
    const str = typeof chunk === 'string' ? chunk : String(chunk);
    return typeof Buffer !== 'undefined'
      ? Buffer.from(str, encoding || 'utf8')
      : new TextEncoder().encode(str);
  }

  write(chunk, encoding) {
    if (this.headersSent) return false;
    if (chunk !== null && chunk !== undefined) {
      this._bodyChunks.push(this._normalizeChunk(chunk, encoding));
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
    if (this.statusMessage === undefined) {
      this.statusMessage = STATUS_CODES[this.statusCode] || 'Unknown';
    }

    if (data !== null && data !== undefined) {
      this._bodyChunks.push(this._normalizeChunk(data, encoding));
    }

    let finalBody = null;
    if (this._bodyChunks.length === 1) {
      finalBody = this._bodyChunks[0];
    } else if (this._bodyChunks.length > 1) {
      finalBody = typeof Buffer !== 'undefined'
        ? Buffer.concat(this._bodyChunks)
        : this._bodyChunks[0];
    }

    const headerPairs = [];
    for (const [lower, val] of Object.entries(this._headers)) {
      const wireName = this._headerNames[lower] || lower;
      if (Array.isArray(val)) {
        for (const item of val) {
          headerPairs.push([wireName, item]);
        }
      } else {
        headerPairs.push([wireName, val]);
      }
    }

    if (this.socket && typeof this.socket._clearTimer === 'function') {
      this.socket._clearTimer();
    }
    const canRespond = typeof __kod_http_respond === 'function' && (!this.socket || !this.socket.destroyed);
    if (canRespond) {
      __kod_http_respond(
        this.reqId,
        this.statusCode,
        JSON.stringify(headerPairs),
        finalBody
      );
    }
    releaseActiveHttpRequest(this.reqId);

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
    this._closing = false;
    this._activeRequests = 0;
    this._closeCallbacks = [];
  }

  listen(port, host = '0.0.0.0', callback) {
    if (typeof host === 'function') {
      callback = host;
      host = '0.0.0.0';
    }
    const p = (port === undefined || port === null) ? 3000 : Number(port);
    const serverId = typeof __kod_http_listen === 'function' ? __kod_http_listen(p, host) : -1;
    if (serverId < 0) {
      const err = new Error(`Failed to bind HTTP server on ${host}:${p}`);
      this.emit('error', err);
      return this;
    }

    this.serverId = serverId;
    this.listening = true;
    this._closing = false;
    this._closeCallbacks = [];
    this._address = typeof __kod_http_address === 'function'
      ? JSON.parse(__kod_http_address(serverId) || 'null')
      : { address: host, family: 'IPv4', port: p };

    if (typeof globalThis.__kod_register_http_server === 'function') {
      globalThis.__kod_register_http_server(serverId, this);
    }

    if (typeof callback === 'function') {
      setTimeout(callback, 0);
    }
    this.emit('listening');
    return this;
  }

  address() {
    return this.listening ? this._address : null;
  }

  _handleEvent(ev) {
    if (!ev || !ev.type || ev.type === 'request') {
      this._handleRequest(ev);
      return;
    }
    if (!globalThis.__kod_active_http_requests) {
      if (ev.chunk_id && typeof __kod_http_take_bytes === 'function') {
        __kod_http_take_bytes(ev.chunk_id);
      }
      return;
    }
    const entry = globalThis.__kod_active_http_requests.get(ev.id);
    if (ev.type === 'body_chunk') {
      const raw = typeof __kod_http_take_bytes === 'function'
        ? __kod_http_take_bytes(ev.chunk_id)
        : null;
      if (entry && !entry.req.aborted && raw && raw.length > 0) {
        const chunk = typeof Buffer !== 'undefined'
          ? Buffer.from(raw.buffer, raw.byteOffset, raw.byteLength)
          : raw;
        entry.req.push(chunk);
      }
    } else if (ev.type === 'body_end') {
      if (entry && !entry.req.aborted) {
        entry.req.complete = true;
        entry.req.push(null);
      }
    } else if (ev.type === 'aborted') {
      releaseActiveHttpRequest(ev.id);
      if (entry) {
        entry.req.aborted = true;
        entry.socket._clearTimer();
        entry.req.destroy();
      }
    }
  }

  _handleRequest(data) {
    const socket = createSocket(data);
    const req = new IncomingMessage(Object.assign({}, data, { socket }));
    const res = new ServerResponse(data.id, socket);

    if (!data.type) {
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
      return;
    }

    if (!globalThis.__kod_active_http_requests) {
      globalThis.__kod_active_http_requests = new Map();
    }
    this._activeRequests += 1;
    globalThis.__kod_active_http_requests.set(data.id, {
      server: this,
      req,
      res,
      socket
    });

    try {
      this.emit('request', req, res);
    } catch (err) {
      console.error('Unhandled error in HTTP request listener:', err);
      if (!res.headersSent && !socket.destroyed) {
        res.writeHead(500, { 'Content-Type': 'text/plain' });
        res.end('Internal Server Error');
      }
    }

    if (data.no_body) {
      queueMicrotask(() => {
        if (!req.aborted && !req.complete) {
          req.complete = true;
          req.push(null);
        }
      });
    }
  }

  _onRequestFinished() {
    if (this._activeRequests > 0) {
      this._activeRequests -= 1;
    }
    this._maybeFinishClose();
  }

  _maybeFinishClose() {
    if (!this._closing || this._activeRequests > 0) {
      return;
    }
    this._closing = false;
    const callbacks = this._closeCallbacks.splice(0);
    setTimeout(() => {
      this.emit('close');
      for (const cb of callbacks) {
        cb();
      }
    }, 0);
  }

  close(callback) {
    if (!this.listening && !this._closing) {
      setTimeout(() => {
        const err = new Error('Server is not running.');
        err.code = 'ERR_SERVER_NOT_RUNNING';
        this.emit('close');
        if (typeof callback === 'function') {
          callback(err);
        }
      }, 0);
      return this;
    }

    if (typeof callback === 'function') {
      this._closeCallbacks.push(callback);
    }

    if (this._closing) {
      return this;
    }

    if (this.serverId !== null) {
      if (typeof __kod_http_close === 'function') {
        __kod_http_close(this.serverId);
      }
      if (typeof globalThis.__kod_unregister_http_server === 'function') {
        globalThis.__kod_unregister_http_server(this.serverId);
      }
    }
    this.listening = false;
    this.serverId = null;
    this._closing = true;
    this._maybeFinishClose();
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

    const headerPairs = [];
    const hdrs = options.headers !== undefined ? options.headers : (isReq ? input.headers : null);
    if (hdrs) {
      if (typeof hdrs.entries === 'function') {
        for (const [k, v] of hdrs.entries()) headerPairs.push([k, v]);
      } else if (Array.isArray(hdrs)) {
        for (const pair of hdrs) {
          if (Array.isArray(pair) && pair.length >= 2) headerPairs.push([pair[0], pair[1]]);
        }
      } else {
        for (const [k, v] of Object.entries(hdrs)) {
          if (Array.isArray(v)) {
            for (const item of v) headerPairs.push([k, item]);
          } else if (v !== undefined) {
            headerPairs.push([k, v]);
          }
        }
      }
    }

    let body = null;
    const rawBody = options.body !== undefined ? options.body : (isReq ? input._bodyBuffer : null);
    if (rawBody !== null && rawBody !== undefined) {
      if (rawBody instanceof Uint8Array) {
        body = rawBody;
      } else if (rawBody instanceof ArrayBuffer) {
        body = new Uint8Array(rawBody);
      } else if (ArrayBuffer.isView(rawBody)) {
        body = new Uint8Array(rawBody.buffer, rawBody.byteOffset, rawBody.byteLength);
      } else {
        const s = String(rawBody);
        body = typeof Buffer !== 'undefined' ? Buffer.from(s, 'utf8') : new TextEncoder().encode(s);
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
        const rawBytes = data.body_chunk_id && typeof __kod_http_take_bytes === 'function'
          ? __kod_http_take_bytes(data.body_chunk_id)
          : null;
        const bodyBuf = rawBytes
          ? (typeof Buffer !== 'undefined'
              ? Buffer.from(rawBytes.buffer, rawBytes.byteOffset, rawBytes.byteLength)
              : rawBytes)
          : (typeof Buffer !== 'undefined' ? Buffer.alloc(0) : new Uint8Array(0));
        if (typeof globalThis.Response === 'function') {
          const respBody = (data.status === 204 || data.status === 304 || method === 'HEAD') && bodyBuf.length === 0
            ? null
            : bodyBuf;
          resolve(new globalThis.Response(respBody, {
            status: data.status,
            statusText: data.status_text,
            headers: data.headers,
            url
          }));
        } else {
          const fallbackHeaders = {};
          if (Array.isArray(data.headers)) {
            for (const [hk, hv] of data.headers) {
              fallbackHeaders[String(hk).toLowerCase()] = hv;
            }
          }
          const textBody = bodyBuf.toString ? bodyBuf.toString('utf8') : new TextDecoder().decode(bodyBuf);
          resolve({
            status: data.status,
            statusText: data.status_text,
            ok: data.status >= 200 && data.status < 300,
            headers: {
              get: (name) => fallbackHeaders[name.toLowerCase()] || null,
              raw: () => Object.assign({}, fallbackHeaders)
            },
            arrayBuffer: () => Promise.resolve(bodyBuf.buffer.slice(bodyBuf.byteOffset, bodyBuf.byteOffset + bodyBuf.byteLength)),
            text: () => Promise.resolve(textBody),
            json: () => {
              try {
                return Promise.resolve(JSON.parse(textBody));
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
      for (const [k, v] of headerPairs) {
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
      __kod_http_client_request(id, method, url, JSON.stringify(headerPairs), body, rejectUnauthorized);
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
      if (Array.isArray(v)) {
        for (const item of v) validateHeaderValue(k, item);
      } else {
        validateHeaderValue(k, v);
      }
    }
    this._bodyChunks = [];

    if (typeof callback === 'function') {
      this.on('response', callback);
    }
  }

  write(chunk, encoding) {
    if (chunk !== null && chunk !== undefined) {
      if (typeof Buffer !== 'undefined' && Buffer.isBuffer(chunk)) {
        this._bodyChunks.push(chunk);
      } else if (chunk instanceof Uint8Array) {
        this._bodyChunks.push(typeof Buffer !== 'undefined' ? Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength) : chunk);
      } else {
        const s = String(chunk);
        this._bodyChunks.push(typeof Buffer !== 'undefined' ? Buffer.from(s, encoding || 'utf8') : new TextEncoder().encode(s));
      }
    }
    return true;
  }

  end(chunk, encoding) {
    if (chunk !== null && chunk !== undefined) {
      this.write(chunk, encoding);
    }
    const reqBody = this._bodyChunks.length > 0
      ? (typeof Buffer !== 'undefined' ? Buffer.concat(this._bodyChunks) : this._bodyChunks[0])
      : undefined;

    globalThis.fetch(this.url, {
      method: this.method,
      headers: this.headers,
      body: reqBody
    })
      .then(res => {
        const headerEntries = Array.from(res.headers.entries());
        const im = new IncomingMessage({
          method: this.method,
          url: this.url,
          headers: headerEntries,
          statusCode: res.status,
          statusMessage: res.statusText
        });

        this.emit('response', im);

        res.arrayBuffer().then(ab => {
          const bytes = new Uint8Array(ab);
          if (bytes.length > 0) {
            im.push(typeof Buffer !== 'undefined' ? Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength) : bytes);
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
  100: 'Continue',
  101: 'Switching Protocols',
  200: 'OK',
  201: 'Created',
  202: 'Accepted',
  203: 'Non-Authoritative Information',
  204: 'No Content',
  205: 'Reset Content',
  206: 'Partial Content',
  300: 'Multiple Choices',
  301: 'Moved Permanently',
  302: 'Found',
  303: 'See Other',
  304: 'Not Modified',
  307: 'Temporary Redirect',
  308: 'Permanent Redirect',
  400: 'Bad Request',
  401: 'Unauthorized',
  402: 'Payment Required',
  403: 'Forbidden',
  404: 'Not Found',
  405: 'Method Not Allowed',
  406: 'Not Acceptable',
  408: 'Request Timeout',
  409: 'Conflict',
  410: 'Gone',
  411: 'Length Required',
  412: 'Precondition Failed',
  413: 'Payload Too Large',
  414: 'URI Too Long',
  415: 'Unsupported Media Type',
  416: 'Range Not Satisfiable',
  418: "I'm a Teapot",
  422: 'Unprocessable Content',
  426: 'Upgrade Required',
  429: 'Too Many Requests',
  431: 'Request Header Fields Too Large',
  500: 'Internal Server Error',
  501: 'Not Implemented',
  502: 'Bad Gateway',
  503: 'Service Unavailable',
  504: 'Gateway Timeout',
  505: 'HTTP Version Not Supported'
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
