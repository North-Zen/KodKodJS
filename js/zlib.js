// Built-in node:zlib implementation for KodKodJS
const { Buffer } = require('node:buffer');

function toHex(buf) {
  if (typeof buf === 'string') {
    return Buffer.from(buf, 'utf8').toString('hex');
  }
  if (Buffer.isBuffer(buf) || buf instanceof Uint8Array) {
    return Buffer.from(buf).toString('hex');
  }
  return '';
}

function gzipSync(buf) {
  const inHex = toHex(buf);
  const outHex = typeof __kod_zlib_gzip === 'function' ? __kod_zlib_gzip(inHex) : '';
  return Buffer.from(outHex, 'hex');
}

function gunzipSync(buf, options) {
  const inHex = toHex(buf);
  const maxOut = options && Number.isFinite(options.maxOutputLength) ? Number(options.maxOutputLength) : 0;
  const outHex = typeof __kod_zlib_gunzip === 'function' ? __kod_zlib_gunzip(inHex, maxOut) : '';
  return Buffer.from(outHex, 'hex');
}

function deflateSync(buf) {
  const inHex = toHex(buf);
  const outHex = typeof __kod_zlib_deflate === 'function' ? __kod_zlib_deflate(inHex) : '';
  return Buffer.from(outHex, 'hex');
}

function inflateSync(buf, options) {
  const inHex = toHex(buf);
  const maxOut = options && Number.isFinite(options.maxOutputLength) ? Number(options.maxOutputLength) : 0;
  const outHex = typeof __kod_zlib_inflate === 'function' ? __kod_zlib_inflate(inHex, maxOut) : '';
  return Buffer.from(outHex, 'hex');
}

function gzip(buf, cb) {
  try {
    const res = gzipSync(buf);
    setTimeout(() => cb(null, res), 0);
  } catch (err) {
    setTimeout(() => cb(err), 0);
  }
}

function gunzip(buf, cb) {
  try {
    const res = gunzipSync(buf);
    setTimeout(() => cb(null, res), 0);
  } catch (err) {
    setTimeout(() => cb(err), 0);
  }
}

function createGzip() {
  const { Transform } = require('node:stream');
  const chunks = [];
  return new Transform({
    transform(chunk, encoding, callback) {
      chunks.push(chunk);
      callback(null);
    },
    flush(callback) {
      try {
        const full = Buffer.concat(chunks.map(c => Buffer.isBuffer(c) ? c : Buffer.from(c)));
        const compressed = gzipSync(full);
        callback(null, compressed);
      } catch (err) {
        callback(err);
      }
    }
  });
}

function createGunzip() {
  const { Transform } = require('node:stream');
  const chunks = [];
  return new Transform({
    transform(chunk, encoding, callback) {
      chunks.push(chunk);
      callback(null);
    },
    flush(callback) {
      try {
        const full = Buffer.concat(chunks.map(c => Buffer.isBuffer(c) ? c : Buffer.from(c)));
        const decompressed = gunzipSync(full);
        callback(null, decompressed);
      } catch (err) {
        callback(err);
      }
    }
  });
}

function createDeflate() {
  const { Transform } = require('node:stream');
  const chunks = [];
  return new Transform({
    transform(chunk, encoding, callback) {
      chunks.push(chunk);
      callback(null);
    },
    flush(callback) {
      try {
        const full = Buffer.concat(chunks.map(c => Buffer.isBuffer(c) ? c : Buffer.from(c)));
        const compressed = deflateSync(full);
        callback(null, compressed);
      } catch (err) {
        callback(err);
      }
    }
  });
}

function createInflate() {
  const { Transform } = require('node:stream');
  const chunks = [];
  return new Transform({
    transform(chunk, encoding, callback) {
      chunks.push(chunk);
      callback(null);
    },
    flush(callback) {
      try {
        const full = Buffer.concat(chunks.map(c => Buffer.isBuffer(c) ? c : Buffer.from(c)));
        const decompressed = inflateSync(full);
        callback(null, decompressed);
      } catch (err) {
        callback(err);
      }
    }
  });
}

const zlib = {
  gzipSync,
  gunzipSync,
  deflateSync,
  inflateSync,
  gzip,
  gunzip,
  createGzip,
  createGunzip,
  createDeflate,
  createInflate,
  default: {
    gzipSync,
    gunzipSync,
    deflateSync,
    inflateSync,
    gzip,
    gunzip,
    createGzip,
    createGunzip,
    createDeflate,
    createInflate
  }
};

module.exports = zlib;
