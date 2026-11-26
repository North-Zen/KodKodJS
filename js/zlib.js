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

function gunzipSync(buf) {
  const inHex = toHex(buf);
  const outHex = typeof __kod_zlib_gunzip === 'function' ? __kod_zlib_gunzip(inHex) : '';
  return Buffer.from(outHex, 'hex');
}

function deflateSync(buf) {
  const inHex = toHex(buf);
  const outHex = typeof __kod_zlib_deflate === 'function' ? __kod_zlib_deflate(inHex) : '';
  return Buffer.from(outHex, 'hex');
}

function inflateSync(buf) {
  const inHex = toHex(buf);
  const outHex = typeof __kod_zlib_inflate === 'function' ? __kod_zlib_inflate(inHex) : '';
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

const zlib = {
  gzipSync,
  gunzipSync,
  deflateSync,
  inflateSync,
  gzip,
  gunzip,
  default: {
    gzipSync,
    gunzipSync,
    deflateSync,
    inflateSync,
    gzip,
    gunzip
  }
};

module.exports = zlib;
