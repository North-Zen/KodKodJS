// Built-in node:https implementation for KodKodJS
const EventEmitter = require('events');
const http = require('http');
const { Buffer } = require('node:buffer');

function pemToString(val) {
  if (typeof val === 'string') return val;
  if (Buffer.isBuffer(val) || val instanceof Uint8Array) {
    return Buffer.from(val).toString('utf8');
  }
  return '';
}

class Server extends http.Server {
  constructor(options, requestListener) {
    if (typeof options === 'function') {
      requestListener = options;
      options = {};
    }
    super(requestListener);
    this.options = options || {};
  }

  listen(port, host = '0.0.0.0', callback) {
    if (typeof host === 'function') {
      callback = host;
      host = '0.0.0.0';
    }
    const p = Number(port) || 443;
    const certPem = pemToString(this.options.cert);
    const keyPem = pemToString(this.options.key);

    const serverId = typeof __kod_https_listen === 'function'
      ? __kod_https_listen(p, host, certPem, keyPem)
      : -1;

    if (serverId < 0) {
      const err = new Error(`Failed to bind HTTPS server on ${host}:${p}`);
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
}

function createServer(options, requestListener) {
  return new Server(options, requestListener);
}

class HttpsClientRequest extends EventEmitter {
  constructor(url, options, callback) {
    super();
    let opts = {};
    let targetUrl = '';

    if (typeof url === 'string') {
      if (typeof options === 'function') {
        callback = options;
        options = {};
      }
      opts = options || {};
      targetUrl = url;
    } else if (typeof url === 'object' && url !== null) {
      if (typeof options === 'function') {
        callback = options;
      }
      opts = url;
      const host = opts.hostname || opts.host || 'localhost';
      const port = opts.port ? `:${opts.port}` : '';
      const path = opts.path || '/';
      const protocol = opts.protocol || 'https:';
      targetUrl = opts.url || `${protocol}//${host}${port}${path}`;
    }

    this.url = targetUrl;
    this.options = opts;
    this.method = (opts.method || 'GET').toUpperCase();
    this.headers = opts.headers || {};
    this.rejectUnauthorized = opts.rejectUnauthorized;
    this.body = '';

    if (typeof callback === 'function') {
      this.on('response', callback);
    }
  }

  write(chunk) {
    if (chunk !== null && chunk !== undefined) {
      this.body += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk);
    }
    return true;
  }

  end(chunk) {
    if (chunk !== null && chunk !== undefined && typeof chunk !== 'function') {
      this.write(chunk);
    }

    globalThis.fetch(this.url, {
      method: this.method,
      headers: this.headers,
      body: this.body || undefined,
      rejectUnauthorized: this.rejectUnauthorized
    })
      .then(res => {
        const im = new http.IncomingMessage({
          method: this.method,
          url: this.url,
          headers: res.headers.raw(),
          statusCode: res.status,
          statusMessage: res.statusText
        });
        im.socket.encrypted = true;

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
  return new HttpsClientRequest(url, options, callback);
}

function get(url, options, callback) {
  const req = request(url, options, callback);
  req.end();
  return req;
}

const globalAgent = { options: {} };

const https = {
  Server,
  createServer,
  request,
  get,
  globalAgent,
  default: {
    Server,
    createServer,
    request,
    get,
    globalAgent
  }
};

module.exports = https;
