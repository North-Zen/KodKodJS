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
      throw new Error('Native crypto hash binding is not available');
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
  if (typeof __kod_crypto_random_bytes !== 'function') {
    throw new Error('Native crypto randomBytes binding is not available');
  }
  const hex = __kod_crypto_random_bytes(len);
  const buf = Buffer.from(hex, 'hex');
  if (typeof callback === 'function') {
    setTimeout(() => callback(null, buf), 0);
    return;
  }
  return buf;
}

function randomUUID() {
  if (typeof __kod_crypto_random_uuid !== 'function') {
    throw new Error('Native crypto randomUUID binding is not available');
  }
  return __kod_crypto_random_uuid();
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
    const err = new RangeError('Input buffers must have the same byte length');
    err.code = 'ERR_CRYPTO_TIMING_SAFE_EQUAL_LENGTH';
    throw err;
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
    this._tail = Buffer.alloc(0);
    this._chunks = [];
    this._emittedLen = 0;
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
    if (typeof __kod_crypto_cipher !== 'function') {
      throw new Error('Native cipher is not available');
    }
    const chunk = toBuffer(data, inputEncoding);
    if (chunk.length === 0) {
      return outputEncoding ? '' : Buffer.alloc(0);
    }

    if (this.algorithm.endsWith('-cbc')) {
      const combined = this._tail.length > 0 ? Buffer.concat([this._tail, chunk]) : chunk;
      const fullLen = combined.length - (combined.length % 16);
      this._tail = combined.subarray(fullLen);
      if (fullLen === 0) {
        return outputEncoding ? '' : Buffer.alloc(0);
      }
      const resJson = __kod_crypto_cipher(
        this.algorithm,
        this._keyHex,
        this._ivHex,
        combined.subarray(0, fullLen).toString('hex'),
        this._aadHex,
        '',
        true,
        false
      );
      const res = JSON.parse(resJson);
      if (!res.ok) throw new Error(res.error || 'Encryption failed');
      const ctHex = res.data_hex || '';
      if (ctHex.length >= 32) {
        this._ivHex = ctHex.slice(-32);
      }
      const out = Buffer.from(ctHex, 'hex');
      return outputEncoding ? out.toString(outputEncoding) : out;
    }

    // Stream ciphers / AEAD GCM: prefix ciphertext equals incremental stream output
    this._chunks.push(chunk);
    const full = Buffer.concat(this._chunks);
    const resJson = __kod_crypto_cipher(
      this.algorithm,
      this._keyHex,
      this._ivHex,
      full.toString('hex'),
      this._aadHex,
      '',
      true,
      true
    );
    const res = JSON.parse(resJson);
    if (!res.ok) throw new Error(res.error || 'Encryption failed');
    if (res.tag_hex) {
      this._authTag = Buffer.from(res.tag_hex, 'hex');
    }
    const fullOut = Buffer.from(res.data_hex || '', 'hex');
    const slice = fullOut.subarray(this._emittedLen);
    this._emittedLen = fullOut.length;
    return outputEncoding ? slice.toString(outputEncoding) : Buffer.from(slice);
  }

  final(outputEncoding) {
    if (this._finalized) throw new Error('Cipher already finalized');
    this._finalized = true;
    if (typeof __kod_crypto_cipher !== 'function') {
      throw new Error('Native cipher is not available');
    }

    if (this.algorithm.endsWith('-cbc')) {
      const resJson = __kod_crypto_cipher(
        this.algorithm,
        this._keyHex,
        this._ivHex,
        this._tail.toString('hex'),
        this._aadHex,
        '',
        true,
        true
      );
      const res = JSON.parse(resJson);
      if (!res.ok) throw new Error(res.error || 'Encryption failed');
      const out = Buffer.from(res.data_hex || '', 'hex');
      return outputEncoding ? out.toString(outputEncoding) : out;
    }

    const full = Buffer.concat(this._chunks);
    const resJson = __kod_crypto_cipher(
      this.algorithm,
      this._keyHex,
      this._ivHex,
      full.toString('hex'),
      this._aadHex,
      '',
      true,
      true
    );
    const res = JSON.parse(resJson);
    if (!res.ok) throw new Error(res.error || 'Encryption failed');
    if (res.tag_hex) {
      this._authTag = Buffer.from(res.tag_hex, 'hex');
    }
    const fullOut = Buffer.from(res.data_hex || '', 'hex');
    const slice = fullOut.subarray(this._emittedLen);
    const out = Buffer.from(slice);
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

function toArrayBuffer(buf) {
  const out = new Uint8Array(buf.length);
  out.set(buf);
  return out.buffer;
}

function normalizeHashName(alg) {
  const raw = typeof alg === 'string' ? alg : (alg && alg.name ? String(alg.name) : '');
  const upper = raw.toUpperCase();
  if (upper === 'SHA-1' || upper === 'SHA1') return 'sha1';
  if (upper === 'SHA-256' || upper === 'SHA256') return 'sha256';
  if (upper === 'SHA-384' || upper === 'SHA384') return 'sha384';
  if (upper === 'SHA-512' || upper === 'SHA512') return 'sha512';
  throw new Error(`Unsupported digest algorithm: ${raw}`);
}

function normalizeAlgObj(alg) {
  if (typeof alg === 'string') return { name: alg };
  if (alg && typeof alg === 'object') return alg;
  throw new TypeError('Algorithm must be a string or object');
}

class CryptoKey {
  constructor(type, extractable, algorithm, usages, rawBytes) {
    this.type = type;
    this.extractable = Boolean(extractable);
    this.algorithm = algorithm;
    this.usages = Array.from(usages || []);
    this._raw = rawBytes;
  }
}

function aesCipherName(algName, keyBytesLen) {
  const bits = keyBytesLen * 8;
  if (algName === 'AES-GCM') {
    if (bits !== 128 && bits !== 256) {
      throw new Error(`Unsupported AES-GCM key length: ${bits} bits`);
    }
    return `aes-${bits}-gcm`;
  }
  if (algName === 'AES-CBC') {
    if (bits !== 128 && bits !== 256) {
      throw new Error(`Unsupported AES-CBC key length: ${bits} bits`);
    }
    return `aes-${bits}-cbc`;
  }
  throw new Error(`Unsupported cipher algorithm: ${algName}`);
}

const subtle = {
  async digest(algorithm, data) {
    const hashName = normalizeHashName(algorithm);
    const dataHex = toHex(data);
    if (typeof __kod_crypto_hash_hex !== 'function') {
      throw new Error('Native crypto hash binding is not available');
    }
    const hex = __kod_crypto_hash_hex(hashName, dataHex);
    return toArrayBuffer(Buffer.from(hex, 'hex'));
  },

  async importKey(format, keyData, algorithm, extractable, keyUsages) {
    if (format !== 'raw') {
      throw new Error(`Unsupported key format: ${format}`);
    }
    const alg = normalizeAlgObj(algorithm);
    const name = String(alg.name).toUpperCase();
    const rawBuf = toBuffer(keyData);
    if (name === 'HMAC') {
      const hashAlg = alg.hash ? normalizeAlgObj(alg.hash) : { name: 'SHA-256' };
      return new CryptoKey(
        'secret',
        extractable,
        { name: 'HMAC', hash: { name: String(hashAlg.name).toUpperCase() }, length: rawBuf.length * 8 },
        keyUsages,
        rawBuf
      );
    }
    if (name === 'AES-GCM' || name === 'AES-CBC') {
      return new CryptoKey(
        'secret',
        extractable,
        { name, length: rawBuf.length * 8 },
        keyUsages,
        rawBuf
      );
    }
    throw new Error(`Unsupported algorithm: ${alg.name}`);
  },

  async exportKey(format, key) {
    if (format !== 'raw') {
      throw new Error(`Unsupported key format: ${format}`);
    }
    if (!key || !key._raw) throw new TypeError('Invalid CryptoKey');
    if (!key.extractable) throw new Error('Key is not extractable');
    return toArrayBuffer(key._raw);
  },

  async generateKey(algorithm, extractable, keyUsages) {
    const alg = normalizeAlgObj(algorithm);
    const name = String(alg.name).toUpperCase();
    if (name === 'HMAC') {
      const hashAlg = alg.hash ? normalizeAlgObj(alg.hash) : { name: 'SHA-256' };
      const byteLen = alg.length ? Math.ceil(Number(alg.length) / 8) : 32;
      const rawBuf = randomBytes(byteLen);
      return new CryptoKey(
        'secret',
        extractable,
        { name: 'HMAC', hash: { name: String(hashAlg.name).toUpperCase() }, length: byteLen * 8 },
        keyUsages,
        rawBuf
      );
    }
    if (name === 'AES-GCM' || name === 'AES-CBC') {
      const bits = Number(alg.length) || 256;
      const rawBuf = randomBytes(bits / 8);
      return new CryptoKey(
        'secret',
        extractable,
        { name, length: bits },
        keyUsages,
        rawBuf
      );
    }
    throw new Error(`Unsupported algorithm: ${alg.name}`);
  },

  async sign(algorithm, key, data) {
    const alg = normalizeAlgObj(algorithm);
    const name = String(alg.name).toUpperCase();
    if (name !== 'HMAC') {
      throw new Error(`Unsupported sign algorithm: ${alg.name}`);
    }
    if (!key || !key._raw) throw new TypeError('Invalid CryptoKey');
    const hashName = normalizeHashName(key.algorithm && key.algorithm.hash ? key.algorithm.hash : 'SHA-256');
    const mac = createHmac(hashName, key._raw).update(toBuffer(data)).digest();
    return toArrayBuffer(mac);
  },

  async verify(algorithm, key, signature, data) {
    const alg = normalizeAlgObj(algorithm);
    const name = String(alg.name).toUpperCase();
    if (name !== 'HMAC') {
      throw new Error(`Unsupported verify algorithm: ${alg.name}`);
    }
    if (!key || !key._raw) throw new TypeError('Invalid CryptoKey');
    const hashName = normalizeHashName(key.algorithm && key.algorithm.hash ? key.algorithm.hash : 'SHA-256');
    const expected = createHmac(hashName, key._raw).update(toBuffer(data)).digest();
    const sigBuf = toBuffer(signature);
    if (expected.length !== sigBuf.length) return false;
    return timingSafeEqual(expected, sigBuf);
  },

  async encrypt(algorithm, key, data) {
    const alg = normalizeAlgObj(algorithm);
    const name = String(alg.name).toUpperCase();
    if (!key || !key._raw) throw new TypeError('Invalid CryptoKey');
    if (typeof __kod_crypto_cipher !== 'function') {
      throw new Error('Native cipher is not available');
    }
    const cipherName = aesCipherName(name, key._raw.length);
    const ivHex = toHex(alg.iv);
    const dataHex = toHex(data);
    const aadHex = alg.additionalData ? toHex(alg.additionalData) : '';
    const res = JSON.parse(__kod_crypto_cipher(
      cipherName,
      key._raw.toString('hex'),
      ivHex,
      dataHex,
      aadHex,
      '',
      true
    ));
    if (!res.ok) throw new Error(res.error || 'Encryption failed');
    const ct = Buffer.from(res.data_hex || '', 'hex');
    if (name === 'AES-GCM') {
      const tagLenBytes = alg.tagLength ? Number(alg.tagLength) / 8 : 16;
      const tag = Buffer.from(res.tag_hex || '', 'hex').slice(0, tagLenBytes);
      return toArrayBuffer(Buffer.concat([ct, tag]));
    }
    return toArrayBuffer(ct);
  },

  async decrypt(algorithm, key, data) {
    const alg = normalizeAlgObj(algorithm);
    const name = String(alg.name).toUpperCase();
    if (!key || !key._raw) throw new TypeError('Invalid CryptoKey');
    if (typeof __kod_crypto_cipher !== 'function') {
      throw new Error('Native cipher is not available');
    }
    const cipherName = aesCipherName(name, key._raw.length);
    const ivHex = toHex(alg.iv);
    const aadHex = alg.additionalData ? toHex(alg.additionalData) : '';
    const fullBuf = toBuffer(data);

    let ctHex;
    let tagHex = '';
    if (name === 'AES-GCM') {
      const tagLenBytes = alg.tagLength ? Number(alg.tagLength) / 8 : 16;
      if (fullBuf.length < tagLenBytes) {
        throw new Error('Ciphertext shorter than authentication tag');
      }
      ctHex = fullBuf.slice(0, fullBuf.length - tagLenBytes).toString('hex');
      tagHex = fullBuf.slice(fullBuf.length - tagLenBytes).toString('hex');
    } else {
      ctHex = fullBuf.toString('hex');
    }

    const res = JSON.parse(__kod_crypto_cipher(
      cipherName,
      key._raw.toString('hex'),
      ivHex,
      ctHex,
      aadHex,
      tagHex,
      false
    ));
    if (!res.ok) throw new Error(res.error || 'Decryption failed');
    return toArrayBuffer(Buffer.from(res.data_hex || '', 'hex'));
  },
};

const webcrypto = {
  getRandomValues,
  randomUUID,
  subtle,
  CryptoKey,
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
  subtle,
  webcrypto,
};
crypto.default = crypto;

module.exports = crypto;
