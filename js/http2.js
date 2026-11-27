// Built-in node:http2 implementation for KodKodJS (backed by Rust `h2` crate)
const EventEmitter = require('events');
const { Buffer } = require('node:buffer');

if (!globalThis.__active_h2_servers) {
  globalThis.__active_h2_servers = new Map();
}
if (!globalThis.__active_h2_sessions) {
  globalThis.__active_h2_sessions = new Map();
}

const constants = {
  NGHTTP2_NO_ERROR: 0x0,
  NGHTTP2_PROTOCOL_ERROR: 0x1,
  NGHTTP2_INTERNAL_ERROR: 0x2,
  NGHTTP2_FLOW_CONTROL_ERROR: 0x3,
  NGHTTP2_SETTINGS_TIMEOUT: 0x4,
  NGHTTP2_STREAM_CLOSED: 0x5,
  NGHTTP2_FRAME_SIZE_ERROR: 0x6,
  NGHTTP2_REFUSED_STREAM: 0x7,
  NGHTTP2_CANCEL: 0x8,
  NGHTTP2_COMPRESSION_ERROR: 0x9,
  NGHTTP2_CONNECT_ERROR: 0xa,
  NGHTTP2_ENHANCE_YOUR_CALM: 0xb,
  NGHTTP2_INADEQUATE_SECURITY: 0xc,
  NGHTTP2_HTTP_1_1_REQUIRED: 0xd,
  NGHTTP2_DEFAULT_WEIGHT: 16,
  HTTP2_HEADER_STATUS: ':status',
  HTTP2_HEADER_METHOD: ':method',
  HTTP2_HEADER_AUTHORITY: ':authority',
  HTTP2_HEADER_SCHEME: ':scheme',
  HTTP2_HEADER_PATH: ':path',
  HTTP2_HEADER_CONTENT_TYPE: 'content-type',
  HTTP2_HEADER_CONTENT_LENGTH: 'content-length',
  HTTP2_METHOD_GET: 'GET',
  HTTP2_METHOD_POST: 'POST',
  HTTP2_METHOD_PUT: 'PUT',
  HTTP2_METHOD_DELETE: 'DELETE',
  HTTP2_METHOD_HEAD: 'HEAD',
  HTTP2_METHOD_OPTIONS: 'OPTIONS',
  HTTP2_METHOD_PATCH: 'PATCH',
  HTTP_STATUS_OK: 200,
  HTTP_STATUS_CREATED: 201,
  HTTP_STATUS_NO_CONTENT: 204,
  HTTP_STATUS_BAD_REQUEST: 400,
  HTTP_STATUS_UNAUTHORIZED: 401,
  HTTP_STATUS_FORBIDDEN: 403,
  HTTP_STATUS_NOT_FOUND: 404,
  HTTP_STATUS_INTERNAL_SERVER_ERROR: 500,
};

const sensitiveHeaders = Symbol('nodejs.http2.sensitiveHeaders');

function toPemString(val) {
  if (!val) return '';
  if (Buffer.isBuffer(val)) return val.toString('utf8');
  return String(val);
}

class Http2ServerRequest extends EventEmitter {
  constructor(item, stream) {
    super();
    this.stream = stream;
    this.httpVersion = '2.0';
    this.httpVersionMajor = 2;
    this.httpVersionMinor = 0;
    this.method = item.method || 'GET';
    this.url = item.url || '/';
    this.headers = Object.assign({
      ':method': this.method,
      ':path': this.url,
      ':scheme': item.scheme || 'http',
    }, item.headers || {});
    this.rawHeaders = [];
    for (const [k, v] of Object.entries(this.headers)) {
      this.rawHeaders.push(k, v);
    }
    this.socket = {
      remoteAddress: '127.0.0.1',
      remotePort: 0,
      encrypted: item.scheme === 'https',
    };
    this.complete = false;
    this._encoding = null;
    this._bodyBuf = item.body_base64 ? Buffer.from(item.body_base64, 'base64') : Buffer.alloc(0);

    queueMicrotask(() => {
      if (this._bodyBuf.length > 0) {
        const chunk = this._encoding ? this._bodyBuf.toString(this._encoding) : this._bodyBuf;
        this.emit('data', chunk);
        this.stream.emit('data', chunk);
      }
      this.complete = true;
      this.emit('end');
      this.stream.emit('end');
    });
  }

  setEncoding(enc) {
    this._encoding = enc;
    return this;
  }
}

class ServerHttp2Stream extends EventEmitter {
  constructor(streamId) {
    super();
    this.id = streamId;
    this.closed = false;
    this.headersSent = false;
    this._status = 200;
    this._headers = {};
    this._chunks = [];
    this._responded = false;
  }

  respond(headers = {}) {
    this._status = Number(headers[':status'] || 200);
    for (const [k, v] of Object.entries(headers)) {
      if (!k.startsWith(':')) {
        this._headers[k.toLowerCase()] = String(v);
      }
    }
    this.headersSent = true;
  }

  write(chunk) {
    if (chunk !== null && chunk !== undefined) {
      this._chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk)));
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
    if (data !== null && data !== undefined) {
      this._chunks.push(
        Buffer.isBuffer(data)
          ? data
          : Buffer.from(String(data), typeof encoding === 'string' ? encoding : 'utf8')
      );
    }
    if (!this._responded) {
      this._responded = true;
      this.closed = true;
      this.headersSent = true;
      const bodyBuf = this._chunks.length > 0 ? Buffer.concat(this._chunks) : Buffer.alloc(0);
      __kod_h2_respond(
        this.id,
        this._status,
        JSON.stringify(this._headers),
        bodyBuf.toString('base64')
      );
      this.emit('finish');
      this.emit('close');
    }
    if (typeof callback === 'function') callback();
    return this;
  }

  close(_code, cb) {
    this.closed = true;
    this.emit('close');
    if (typeof cb === 'function') cb();
  }
}

class Http2ServerResponse extends EventEmitter {
  constructor(stream) {
    super();
    this.stream = stream;
    this.statusCode = 200;
    this.headersSent = false;
    this.finished = false;
    this._headers = {};
  }

  setHeader(name, value) {
    this._headers[String(name).toLowerCase()] = String(value);
    return this;
  }

  getHeader(name) {
    return this._headers[String(name).toLowerCase()];
  }

  removeHeader(name) {
    delete this._headers[String(name).toLowerCase()];
  }

  writeHead(statusCode, statusMessage, headers) {
    if (typeof statusMessage === 'object' && statusMessage !== null) {
      headers = statusMessage;
      statusMessage = undefined;
    }
    this.statusCode = statusCode;
    if (headers && typeof headers === 'object') {
      for (const [k, v] of Object.entries(headers)) {
        this.setHeader(k, v);
      }
    }
    this.headersSent = true;
    return this;
  }

  write(chunk) {
    this.headersSent = true;
    return this.stream.write(chunk);
  }

  end(data, encoding, callback) {
    this.headersSent = true;
    this.finished = true;
    this.stream._status = this.statusCode;
    for (const [k, v] of Object.entries(this._headers)) {
      this.stream._headers[k] = v;
    }
    const ret = this.stream.end(data, encoding, callback);
    this.emit('finish');
    return ret;
  }
}

function attachHttp2Server(server, options, requestListener, isSecure) {
  server._options = options || {};
  server._isSecure = isSecure;
  server._serverId = null;
  server._port = 0;
  server._host = '127.0.0.1';

  if (typeof requestListener === 'function') {
    server.on('request', requestListener);
  }

  server._handleRequest = (item) => {
    const stream = new ServerHttp2Stream(item.stream_id);
    const h2Req = new Http2ServerRequest(item, stream);
    const h2Res = new Http2ServerResponse(stream);
    server.emit('stream', stream, h2Req.headers, 0);
    server.emit('request', h2Req, h2Res);
  };

  server.listen = (...args) => {
    let port = 0;
    let host = '127.0.0.1';
    let cb = null;
    for (const arg of args) {
      if (typeof arg === 'number') port = arg;
      else if (typeof arg === 'string') host = arg;
      else if (typeof arg === 'function') cb = arg;
    }
    if (typeof cb === 'function') {
      server.once('listening', cb);
    }

    const certPem = isSecure ? toPemString(server._options.cert) : '';
    const keyPem = isSecure ? toPemString(server._options.key) : '';
    const raw = __kod_h2_listen(port, host, certPem, keyPem);
    const parsed = JSON.parse(raw);
    if (parsed.error) {
      setTimeout(() => server.emit('error', new Error(parsed.error)), 0);
      return server;
    }

    server._serverId = parsed.id;
    server._port = parsed.port;
    server._host = host || '127.0.0.1';
    globalThis.__active_h2_servers.set(server._serverId, server);
    setTimeout(() => server.emit('listening'), 0);
    return server;
  };

  server.close = (cb) => {
    if (typeof cb === 'function') {
      server.once('close', cb);
    }
    if (server._serverId !== null) {
      __kod_h2_close_server(server._serverId);
      globalThis.__active_h2_servers.delete(server._serverId);
      server._serverId = null;
    }
    setTimeout(() => server.emit('close'), 0);
    return server;
  };

  server.address = () => {
    if (server._serverId === null) return null;
    return { address: server._host, family: 'IPv4', port: server._port };
  };

  server.setTimeout = (_ms, _cb) => server;
}

class Http2Server extends EventEmitter {
  constructor(options, requestListener) {
    super();
    if (typeof options === 'function') {
      requestListener = options;
      options = {};
    }
    attachHttp2Server(this, options, requestListener, false);
  }
}

class Http2SecureServer extends EventEmitter {
  constructor(options, requestListener) {
    super();
    if (typeof options === 'function') {
      requestListener = options;
      options = {};
    }
    attachHttp2Server(this, options, requestListener, true);
  }
}

class ClientHttp2Stream extends EventEmitter {
  constructor(session, headers = {}) {
    super();
    this.session = session;
    this.requestHeaders = headers;
    this.closed = false;
    this._chunks = [];
    this._encoding = null;
    this._streamId = null;
  }

  setEncoding(enc) {
    this._encoding = enc;
    return this;
  }

  write(chunk) {
    if (chunk !== null && chunk !== undefined) {
      this._chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk)));
    }
    return true;
  }

  end(chunk) {
    if (chunk !== null && chunk !== undefined && typeof chunk !== 'function') {
      this.write(chunk);
    }
    const method = String(this.requestHeaders[':method'] || 'GET').toUpperCase();
    const path = String(this.requestHeaders[':path'] || '/');
    const cleanHeaders = {};
    for (const [k, v] of Object.entries(this.requestHeaders)) {
      if (!k.startsWith(':')) {
        cleanHeaders[k.toLowerCase()] = String(v);
      }
    }
    const bodyBuf = this._chunks.length > 0 ? Buffer.concat(this._chunks) : Buffer.alloc(0);
    const raw = __kod_h2_request(
      this.session._sessionId,
      method,
      path,
      JSON.stringify(cleanHeaders),
      bodyBuf.toString('base64')
    );
    const parsed = JSON.parse(raw);
    if (parsed.error) {
      setTimeout(() => this.emit('error', new Error(parsed.error)), 0);
      return this;
    }
    this._streamId = parsed.stream_id;
    this.session._streams.set(this._streamId, this);
    return this;
  }

  close(_code, cb) {
    this.closed = true;
    this.emit('close');
    if (typeof cb === 'function') cb();
  }
}

class ClientHttp2Session extends EventEmitter {
  constructor(authority, options = {}) {
    super();
    this.authority = authority;
    this.options = options || {};
    this.closed = false;
    this.destroyed = false;
    this._streams = new Map();
    this._sessionId = null;

    const rejectUnauthorized = this.options.rejectUnauthorized !== false;
    const raw = __kod_h2_connect(authority, rejectUnauthorized);
    const parsed = JSON.parse(raw);
    if (parsed.error) {
      setTimeout(() => this.emit('error', new Error(parsed.error)), 0);
      return;
    }
    this._sessionId = parsed.id;
    globalThis.__active_h2_sessions.set(this._sessionId, this);
  }

  _handleEvent(ev) {
    if (ev.type === 'connect') {
      this.emit('connect', this);
    } else if (ev.type === 'session_error') {
      this.emit('error', new Error(ev.error));
    } else if (ev.type === 'close') {
      globalThis.__active_h2_sessions.delete(this._sessionId);
      this.closed = true;
      this.emit('close');
    } else if (ev.type === 'response') {
      const stream = this._streams.get(ev.stream_id);
      if (stream) {
        const respHeaders = Object.assign({ ':status': ev.status }, ev.headers || {});
        stream.emit('response', respHeaders, 0);
      }
    } else if (ev.type === 'data') {
      const stream = this._streams.get(ev.stream_id);
      if (stream) {
        const buf = Buffer.from(ev.data_base64, 'base64');
        if (stream._encoding) {
          stream.emit('data', buf.toString(stream._encoding));
        } else {
          stream.emit('data', buf);
        }
      }
    } else if (ev.type === 'end') {
      const stream = this._streams.get(ev.stream_id);
      if (stream) {
        this._streams.delete(ev.stream_id);
        stream.closed = true;
        stream.emit('end');
        stream.emit('close');
      }
    } else if (ev.type === 'stream_error') {
      const stream = this._streams.get(ev.stream_id);
      if (stream) {
        this._streams.delete(ev.stream_id);
        stream.emit('error', new Error(ev.error));
      }
    }
  }

  request(headers = {}) {
    return new ClientHttp2Stream(this, headers);
  }

  close(callback) {
    if (typeof callback === 'function') {
      if (this.closed) {
        setTimeout(callback, 0);
      } else {
        this.once('close', callback);
      }
    }
    if (!this.closed && this._sessionId !== null) {
      this.closed = true;
      __kod_h2_close(this._sessionId);
    }
  }

  destroy() {
    this.destroyed = true;
    this.close();
  }
}

function createServer(options, onRequestHandler) {
  return new Http2Server(options, onRequestHandler);
}

function createSecureServer(options, onRequestHandler) {
  return new Http2SecureServer(options, onRequestHandler);
}

function connect(authority, options, listener) {
  if (typeof options === 'function') {
    listener = options;
    options = {};
  }
  const session = new ClientHttp2Session(authority, options);
  if (typeof listener === 'function') {
    session.on('connect', listener);
  }
  return session;
}

function getDefaultSettings() {
  return {
    headerTableSize: 4096,
    enablePush: true,
    initialWindowSize: 65535,
    maxFrameSize: 16384,
    maxConcurrentStreams: 4294967295,
    maxHeaderListSize: 65535,
    enableConnectProtocol: false,
  };
}

function getPackedSettings(_settings) {
  return Buffer.alloc(0);
}

function getUnpackedSettings(_buf) {
  return getDefaultSettings();
}

module.exports = {
  constants,
  createServer,
  createSecureServer,
  connect,
  Http2ServerRequest,
  Http2ServerResponse,
  Http2Server,
  Http2SecureServer,
  ClientHttp2Session,
  ClientHttp2Stream,
  ServerHttp2Stream,
  getDefaultSettings,
  getPackedSettings,
  getUnpackedSettings,
  sensitiveHeaders,
};
