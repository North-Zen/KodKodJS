// Built-in node:crypto implementation for KodKodJS
const { Buffer } = require('node:buffer');

class Hash {
  constructor(algorithm) {
    this.algorithm = algorithm;
    this._data = '';
  }

  update(data, inputEncoding) {
    if (typeof data === 'string') {
      this._data += data;
    } else if (Buffer.isBuffer(data) || data instanceof Uint8Array) {
      this._data += Buffer.from(data).toString('utf8');
    } else {
      this._data += String(data);
    }
    return this;
  }

  digest(encoding) {
    const hex = typeof __kod_crypto_hash === 'function' ? __kod_crypto_hash(this.algorithm, this._data) : '';
    if (!encoding) {
      return Buffer.from(hex, 'hex');
    }
    if (encoding === 'hex') {
      return hex;
    }
    const buf = Buffer.from(hex, 'hex');
    return buf.toString(encoding);
  }
}

function createHash(algorithm) {
  return new Hash(algorithm);
}

function randomBytes(size, callback) {
  const len = Number(size) || 0;
  const hex = typeof __kod_crypto_random_bytes === 'function' ? __kod_crypto_random_bytes(len) : '';
  const buf = Buffer.from(hex, 'hex');
  if (typeof callback === 'function') {
    setTimeout(() => callback(null, buf), 0);
    return;
  }
  return buf;
}

function randomUUID() {
  return typeof __kod_crypto_random_uuid === 'function'
    ? __kod_crypto_random_uuid()
    : '00000000-0000-0000-0000-000000000000';
}

const crypto = {
  createHash,
  randomBytes,
  randomUUID,
  default: { createHash, randomBytes, randomUUID }
};

module.exports = crypto;
