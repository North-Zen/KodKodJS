// Built-in node:crypto implementation for KodKodJS
const { Buffer } = require('node:buffer');

function toHex(data, inputEncoding) {
  if (Buffer.isBuffer(data)) return data.toString('hex');
  if (data instanceof ArrayBuffer) return Buffer.from(new Uint8Array(data)).toString('hex');
  if (ArrayBuffer.isView(data)) {
    return Buffer.from(data.buffer, data.byteOffset, data.byteLength).toString('hex');
  }
  if (typeof data === 'string') {
    return Buffer.from(data, inputEncoding || 'utf8').toString('hex');
  }
  return Buffer.from(String(data), 'utf8').toString('hex');
}

function toBuffer(data, inputEncoding) {
  if (Buffer.isBuffer(data)) return data;
  if (data instanceof ArrayBuffer) return Buffer.from(new Uint8Array(data));
  if (ArrayBuffer.isView(data)) {
    return Buffer.from(data.buffer, data.byteOffset, data.byteLength);
  }
  if (typeof data === 'string') {
    return Buffer.from(data, inputEncoding || 'utf8');
  }
  return Buffer.from(String(data), 'utf8');
}

class Hash {
  constructor(algorithm) {
    this.algorithm = String(algorithm);
    this._chunks = [];
  }

  update(data, inputEncoding) {
    this._chunks.push(toBuffer(data, inputEncoding));
    return this;
  }

  digest(encoding) {
    const dataHex = Buffer.concat(this._chunks).toString('hex');
    let hex;
    if (typeof __kod_crypto_hash_hex === 'function') {
      hex = __kod_crypto_hash_hex(this.algorithm, dataHex);
    } else if (typeof __kod_crypto_hash === 'function') {
      hex = __kod_crypto_hash(this.algorithm, Buffer.concat(this._chunks).toString('utf8'));
    } else {
      hex = '';
    }
    const buf = Buffer.from(hex, 'hex');
    if (!encoding) return buf;
    if (encoding === 'hex') return hex;
    return buf.toString(encoding);
  }
}

class Hmac {
  constructor(algorithm, key) {
    this.algorithm = String(algorithm);
    this._keyHex = toHex(key);
    this._chunks = [];
  }

  update(data, inputEncoding) {
    this._chunks.push(toBuffer(data, inputEncoding));
    return this;
  }

  digest(encoding) {
    const dataHex = Buffer.concat(this._chunks).toString('hex');
    if (typeof __kod_crypto_hmac !== 'function') {
      throw new Error('Native HMAC is not available');
    }
    const hex = __kod_crypto_hmac(this.algorithm, this._keyHex, dataHex);
    const buf = Buffer.from(hex, 'hex');
    if (!encoding) return buf;
    if (encoding === 'hex') return hex;
    return buf.toString(encoding);
  }
}

function createHash(algorithm) {
  return new Hash(algorithm);
}

function createHmac(algorithm, key) {
  return new Hmac(algorithm, key);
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

function pbkdf2Sync(password, salt, iterations, keylen, digest = 'sha256') {
  if (typeof __kod_crypto_pbkdf2 !== 'function') {
    throw new Error('Native pbkdf2 is not available');
  }
  const passHex = toHex(password);
  const saltHex = toHex(salt);
  const hex = __kod_crypto_pbkdf2(passHex, saltHex, Number(iterations), Number(keylen), String(digest));
  return Buffer.from(hex, 'hex');
}

function pbkdf2(password, salt, iterations, keylen, digest, callback) {
  if (typeof digest === 'function') {
    callback = digest;
    digest = 'sha256';
  }
  setTimeout(() => {
    try {
      const derived = pbkdf2Sync(password, salt, iterations, keylen, digest);
      callback(null, derived);
    } catch (err) {
      callback(err);
    }
  }, 0);
}

function timingSafeEqual(a, b) {
  if (!ArrayBuffer.isView(a) || !ArrayBuffer.isView(b)) {
    throw new TypeError('Arguments must be Buffer, TypedArray, or DataView');
  }
  if (a.byteLength !== b.byteLength) {
    throw new RangeError('Input buffers must have the same byte length');
  }
  if (typeof __kod_crypto_timing_safe_equal !== 'function') {
    throw new Error('Native timingSafeEqual is not available');
  }
  return __kod_crypto_timing_safe_equal(toHex(a), toHex(b));
}

class Cipheriv {
  constructor(algorithm, key, iv) {
    this.algorithm = String(algorithm).toLowerCase();
    this._keyHex = toHex(key);
    this._ivHex = toHex(iv);
    this._chunks = [];
    this._aadHex = '';
    this._authTag = null;
    this._finalized = false;
  }

  setAAD(buffer) {
    this._aadHex = toHex(buffer);
    return this;
  }

  update(data, inputEncoding, outputEncoding) {
    if (this._finalized) throw new Error('Cipher already finalized');
    this._chunks.push(toBuffer(data, inputEncoding));
    return outputEncoding ? '' : Buffer.alloc(0);
  }

  final(outputEncoding) {
    if (this._finalized) throw new Error('Cipher already finalized');
    this._finalized = true;
    if (typeof __kod_crypto_cipher !== 'function') {
      throw new Error('Native cipher is not available');
    }
    const dataHex = Buffer.concat(this._chunks).toString('hex');
    const resJson = __kod_crypto_cipher(
      this.algorithm,
      this._keyHex,
      this._ivHex,
      dataHex,
      this._aadHex,
      '',
      true
    );
    const res = JSON.parse(resJson);
    if (!res.ok) throw new Error(res.error || 'Encryption failed');
    if (res.tag_hex) {
      this._authTag = Buffer.from(res.tag_hex, 'hex');
    }
    const out = Buffer.from(res.data_hex || '', 'hex');
    return outputEncoding ? out.toString(outputEncoding) : out;
  }

  getAuthTag() {
    if (!this._finalized || !this._authTag) {
      throw new Error('Auth tag not available before final() or on non-AEAD cipher');
    }
    return this._authTag;
  }
}

class Decipheriv {
  constructor(algorithm, key, iv) {
    this.algorithm = String(algorithm).toLowerCase();
    this._keyHex = toHex(key);
    this._ivHex = toHex(iv);
    this._chunks = [];
    this._aadHex = '';
    this._tagHex = '';
    this._finalized = false;
  }

  setAAD(buffer) {
    this._aadHex = toHex(buffer);
    return this;
  }

  setAuthTag(buffer) {
    this._tagHex = toHex(buffer);
    return this;
  }

  update(data, inputEncoding, outputEncoding) {
    if (this._finalized) throw new Error('Decipher already finalized');
    this._chunks.push(toBuffer(data, inputEncoding));
    return outputEncoding ? '' : Buffer.alloc(0);
  }

  final(outputEncoding) {
    if (this._finalized) throw new Error('Decipher already finalized');
    this._finalized = true;
    if (typeof __kod_crypto_cipher !== 'function') {
      throw new Error('Native decipher is not available');
    }
    const dataHex = Buffer.concat(this._chunks).toString('hex');
    const resJson = __kod_crypto_cipher(
      this.algorithm,
      this._keyHex,
      this._ivHex,
      dataHex,
      this._aadHex,
      this._tagHex,
      false
    );
    const res = JSON.parse(resJson);
    if (!res.ok) throw new Error(res.error || 'Decryption failed');
    const out = Buffer.from(res.data_hex || '', 'hex');
    return outputEncoding ? out.toString(outputEncoding) : out;
  }
}

function createCipheriv(algorithm, key, iv) {
  return new Cipheriv(algorithm, key, iv);
}

function createDecipheriv(algorithm, key, iv) {
  return new Decipheriv(algorithm, key, iv);
}

function getRandomValues(typedArray) {
  if (!ArrayBuffer.isView(typedArray) || typedArray instanceof DataView) {
    throw new TypeError('Argument must be an integer TypedArray');
  }
  if (typedArray instanceof Float32Array || typedArray instanceof Float64Array) {
    throw new TypeError('Argument must be an integer TypedArray');
  }
  const bytes = randomBytes(typedArray.byteLength);
  const view = new Uint8Array(typedArray.buffer, typedArray.byteOffset, typedArray.byteLength);
  view.set(bytes);
  return typedArray;
}

const webcrypto = {
  getRandomValues,
  randomUUID
};

const crypto = {
  createHash,
  createHmac,
  randomBytes,
  randomUUID,
  pbkdf2Sync,
  pbkdf2,
  timingSafeEqual,
  createCipheriv,
  createDecipheriv,
  getRandomValues,
  webcrypto,
};
crypto.default = crypto;

module.exports = crypto;
