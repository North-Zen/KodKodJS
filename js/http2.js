// Built-in node:http2 implementation for KodKodJS (bridged over http/https)
const EventEmitter = require('events');
const http = require('http');
const https = require('https');
const { Buffer } = require('node:buffer');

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

class Http2ServerRequest extends EventEmitter {
  constructor(req, stream) {
    super();
    this._req = req;
    this.stream = stream;
    this.httpVersion = '2.0';
    this.httpVersionMajor = 2;
    this.httpVersionMinor = 0;
    this.method = req.method || 'GET';
    this.url = req.url || '/';
    this.headers = Object.assign({
      ':method': this.method,
      ':path': this.url,
      ':scheme': 'http',
    }, req.headers || {});
    this.rawHeaders = req.rawHeaders || [];
    this.socket = req.socket;
    this.complete = false;

    req.on('data', (chunk) => this.emit('data', chunk));
    req.on('end', () => {
      this.complete = true;
      this.emit('end');
    });
    req.on('error', (err) => this.emit('error', err));
  }

  setEncoding(enc) {
    if (typeof this._req.setEncoding === 'function') {
      this._req.setEncoding(enc);
    }
    return this;
  }
}

class Http2ServerResponse extends EventEmitter {
  constructor(res, stream) {
    super();
    this._res = res;
    this.stream = stream;
    this.statusCode = 200;
    this.headersSent = false;
    this.finished = false;
  }

  setHeader(name, value) {
    this._res.setHeader(name, value);
    return this;
  }

  getHeader(name) {
    return this._res.getHeader(name);
  }

  removeHeader(name) {
    this._res.removeHeader(name);
  }

  writeHead(statusCode, statusMessage, headers) {
    if (typeof statusMessage === 'object' && statusMessage !== null) {
      headers = statusMessage;
      statusMessage = undefined;
    }
    this.statusCode = statusCode;
    this.headersSent = true;
    return this._res.writeHead(statusCode, statusMessage, headers);
  }

  write(chunk, encoding, callback) {
    this.headersSent = true;
    return this._res.write(chunk, encoding, callback);
  }

  end(data, encoding, callback) {
    this.headersSent = true;
    this.finished = true;
    const ret = this._res.end(data, encoding, callback);
    this.emit('finish');
    return ret;
  }
}

class ServerHttp2Stream extends EventEmitter {
  constructor(req, res) {
    super();
    this._req = req;
    this._res = res;
    this.id = 1;
    this.closed = false;
    this.headersSent = false;

    req.on('data', (chunk) => this.emit('data', chunk));
    req.on('end', () => this.emit('end'));
    req.on('error', (err) => this.emit('error', err));
  }

  respond(headers = {}) {
    const status = Number(headers[':status'] || 200);
    const outHeaders = {};
    for (const [k, v] of Object.entries(headers)) {
      if (!k.startsWith(':')) {
        outHeaders[k] = v;
      }
    }
    this.headersSent = true;
    this._res.writeHead(status, outHeaders);
  }

  write(chunk, encoding, callback) {
    return this._res.write(chunk, encoding, callback);
  }

  end(data, encoding, callback) {
    this.closed = true;
    return this._res.end(data, encoding, callback);
  }

  close(_code, cb) {
    this.closed = true;
    this.emit('close');
    if (typeof cb === 'function') cb();
  }
}

function attachHttp2Bridge(server, options, requestListener, isSecure) {
  const emitter = server;
  if (typeof requestListener === 'function') {
    emitter.on('request', requestListener);
  }

  const baseServer = isSecure
    ? https.createServer(options || {})
    : http.createServer();

  baseServer.on('request', (req, res) => {
    const stream = new ServerHttp2Stream(req, res);
    const h2Req = new Http2ServerRequest(req, stream);
    const h2Res = new Http2ServerResponse(res, stream);
    emitter.emit('stream', stream, h2Req.headers, 0);
    emitter.emit('request', h2Req, h2Res);
  });

  baseServer.on('listening', () => emitter.emit('listening'));
  baseServer.on('error', (err) => emitter.emit('error', err));
  baseServer.on('close', () => emitter.emit('close'));

  emitter._baseServer = baseServer;
  emitter.listen = (...args) => {
    baseServer.listen(...args);
    return emitter;
  };
  emitter.close = (cb) => {
    baseServer.close(cb);
    return emitter;
  };
  emitter.address = () => (typeof baseServer.address === 'function' ? baseServer.address() : null);
  emitter.setTimeout = (ms, cb) => {
    if (typeof baseServer.setTimeout === 'function') baseServer.setTimeout(ms, cb);
    return emitter;
  };
  return emitter;
}

class Http2Server extends EventEmitter {
  constructor(options, requestListener) {
    super();
    if (typeof options === 'function') {
      requestListener = options;
      options = {};
    }
    attachHttp2Bridge(this, options, requestListener, false);
  }
}

class Http2SecureServer extends EventEmitter {
  constructor(options, requestListener) {
    super();
    if (typeof options === 'function') {
      requestListener = options;
      options = {};
    }
    attachHttp2Bridge(this, options, requestListener, true);
  }
}

class ClientHttp2Stream extends EventEmitter {
  constructor(session, authority, headers = {}) {
    super();
    this.session = session;
    this.authority = authority;
    this.requestHeaders = headers;
    this.closed = false;
    this._chunks = [];
    this._encoding = null;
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
    const method = (this.requestHeaders[':method'] || 'GET').toUpperCase();
    const path = this.requestHeaders[':path'] || '/';
    const cleanHeaders = {};
    for (const [k, v] of Object.entries(this.requestHeaders)) {
      if (!k.startsWith(':')) {
        cleanHeaders[k] = v;
      }
    }

    const base = this.authority.replace(/\/$/, '');
    const targetUrl = `${base}${path.startsWith('/') ? path : '/' + path}`;
    const bodyBuf = this._chunks.length > 0 ? Buffer.concat(this._chunks) : undefined;
    const isHttps = targetUrl.startsWith('https://');
    const transport = isHttps ? https : http;

    const req = transport.request(targetUrl, {
      method,
      headers: cleanHeaders,
      rejectUnauthorized: this.session.options.rejectUnauthorized,
    }, (res) => {
      const respHeaders = Object.assign({ ':status': res.statusCode }, res.headers || {});
      this.emit('response', respHeaders, 0);
      res.on('data', (d) => {
        if (this._encoding) {
          this.emit('data', Buffer.from(d).toString(this._encoding));
        } else {
          this.emit('data', d);
        }
      });
      res.on('end', () => {
        this.closed = true;
        this.emit('end');
        this.emit('close');
      });
    });

    req.on('error', (err) => {
      this.emit('error', err);
    });

    if (bodyBuf && bodyBuf.length > 0) {
      req.write(bodyBuf);
    }
    req.end();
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

    setTimeout(() => {
      if (!this.closed && !this.destroyed) {
        this.emit('connect', this);
      }
    }, 0);
  }

  request(headers = {}) {
    return new ClientHttp2Stream(this, this.authority, headers);
  }

  close(callback) {
    this.closed = true;
    setTimeout(() => {
      this.emit('close');
      if (typeof callback === 'function') callback();
    }, 0);
  }

  destroy() {
    this.destroyed = true;
    this.closed = true;
    this.emit('close');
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
