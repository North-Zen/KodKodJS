// Built-in node:buffer implementation for KodKodJS

const b64chars = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
const b64lookup = new Uint8Array(256);
for (let i = 0; i < b64chars.length; i++) {
  b64lookup[b64chars.charCodeAt(i)] = i;
}

function bytesToBase64(bytes) {
  let result = '';
  const len = bytes.length;
  const extraBytes = len % 3;
  const mainLen = len - extraBytes;

  for (let i = 0; i < mainLen; i += 3) {
    const b0 = bytes[i];
    const b1 = bytes[i + 1];
    const b2 = bytes[i + 2];
    result += b64chars[b0 >> 2];
    result += b64chars[((b0 & 3) << 4) | (b1 >> 4)];
    result += b64chars[((b1 & 15) << 2) | (b2 >> 6)];
    result += b64chars[b2 & 63];
  }

  if (extraBytes === 1) {
    const b0 = bytes[mainLen];
    result += b64chars[b0 >> 2];
    result += b64chars[(b0 & 3) << 4];
    result += '==';
  } else if (extraBytes === 2) {
    const b0 = bytes[mainLen];
    const b1 = bytes[mainLen + 1];
    result += b64chars[b0 >> 2];
    result += b64chars[((b0 & 3) << 4) | (b1 >> 4)];
    result += b64chars[(b1 & 15) << 2];
    result += '=';
  }

  return result;
}

function base64ToBytes(b64) {
  b64 = String(b64).replace(/[^A-Za-z0-9+/=]/g, '');
  const len = b64.length;
  if (len === 0) return new Uint8Array(0);

  let placeHolders = 0;
  if (b64.charAt(len - 1) === '=') placeHolders++;
  if (b64.charAt(len - 2) === '=') placeHolders++;

  const byteLen = Math.floor((len * 3) / 4) - placeHolders;
  const bytes = new Uint8Array(Math.max(0, byteLen));

  let cur = 0;
  for (let i = 0; i < len; i += 4) {
    const c0 = b64lookup[b64.charCodeAt(i)];
    const c1 = b64lookup[b64.charCodeAt(i + 1)];
    const c2 = b64lookup[b64.charCodeAt(i + 2)];
    const c3 = b64lookup[b64.charCodeAt(i + 3)];

    if (cur < bytes.length) bytes[cur++] = (c0 << 2) | (c1 >> 4);
    if (cur < bytes.length) bytes[cur++] = ((c1 & 15) << 4) | (c2 >> 2);
    if (cur < bytes.length) bytes[cur++] = ((c2 & 3) << 6) | (c3 & 63);
  }
  return bytes;
}

function utf8ToBytes(str) {
  const bytes = [];
  for (let i = 0; i < str.length; i++) {
    let charcode = str.charCodeAt(i);
    if (charcode < 0x80) {
      bytes.push(charcode);
    } else if (charcode < 0x800) {
      bytes.push(0xc0 | (charcode >> 6), 0x80 | (charcode & 0x3f));
    } else if (charcode < 0xd800 || charcode >= 0xe000) {
      bytes.push(
        0xe0 | (charcode >> 12),
        0x80 | ((charcode >> 6) & 0x3f),
        0x80 | (charcode & 0x3f)
      );
    } else {
      i++;
      charcode = 0x10000 + (((charcode & 0x3ff) << 10) | (str.charCodeAt(i) & 0x3ff));
      bytes.push(
        0xf0 | (charcode >> 18),
        0x80 | ((charcode >> 12) & 0x3f),
        0x80 | ((charcode >> 6) & 0x3f),
        0x80 | (charcode & 0x3f)
      );
    }
  }
  return new Uint8Array(bytes);
}

function bytesToUtf8(bytes) {
  let encoded = '';
  for (let i = 0; i < bytes.length; i++) {
    encoded += '%' + bytes[i].toString(16).padStart(2, '0');
  }
  try {
    return decodeURIComponent(encoded);
  } catch (_) {
    let res = '';
    for (let i = 0; i < bytes.length; i++) {
      res += String.fromCharCode(bytes[i]);
    }
    return res;
  }
}

class Buffer extends Uint8Array {
  constructor(arg, byteOffsetOrEncoding, length) {
    if (typeof arg === 'number') {
      super(arg);
    } else if (typeof arg === 'string') {
      const b = utf8ToBytes(arg);
      super(b.buffer, b.byteOffset, b.byteLength);
    } else if (arg instanceof ArrayBuffer) {
      if (typeof byteOffsetOrEncoding === 'number' && typeof length === 'number') {
        super(arg, byteOffsetOrEncoding, length);
      } else if (typeof byteOffsetOrEncoding === 'number') {
        super(arg, byteOffsetOrEncoding);
      } else {
        super(arg);
      }
    } else if (arg instanceof Uint8Array) {
      super(arg.buffer, arg.byteOffset, arg.byteLength);
    } else if (Array.isArray(arg)) {
      super(arg);
    } else {
      super(0);
    }
    this._isBuffer = true;
  }

  static byteLength(string, encoding = 'utf8') {
    if (typeof string !== 'string') {
      if (ArrayBuffer.isView(string) || string instanceof ArrayBuffer) {
        return string.byteLength;
      }
      string = String(string);
    }
    const enc = (encoding || 'utf8').toLowerCase();
    if (enc === 'hex') {
      return Math.floor(string.length / 2);
    }
    if (enc === 'base64') {
      return base64ToBytes(string).length;
    }
    if (enc === 'ascii' || enc === 'latin1' || enc === 'binary') {
      return string.length;
    }
    return utf8ToBytes(string).length;
  }

  static from(value, encoding = 'utf8') {
    if (typeof value === 'string') {
      const enc = (encoding || 'utf8').toLowerCase();
      if (enc === 'hex') {
        const len = Math.floor(value.length / 2);
        const bytes = new Uint8Array(len);
        for (let i = 0; i < len; i++) {
          bytes[i] = parseInt(value.substr(i * 2, 2), 16);
        }
        return new Buffer(bytes);
      }
      if (enc === 'base64') {
        return new Buffer(base64ToBytes(value));
      }
      if (enc === 'latin1' || enc === 'binary' || enc === 'ascii') {
        const bytes = new Uint8Array(value.length);
        for (let i = 0; i < value.length; i++) {
          bytes[i] = value.charCodeAt(i) & 0xff;
        }
        return new Buffer(bytes);
      }
      return new Buffer(value, encoding);
    }
    if (value instanceof Uint8Array) {
      const copy = new Uint8Array(value.byteLength);
      copy.set(value);
      return new Buffer(copy);
    }
    if (Array.isArray(value)) {
      return new Buffer(value);
    }
    if (value instanceof ArrayBuffer) {
      return new Buffer(new Uint8Array(value));
    }
    return new Buffer(0);
  }

  static alloc(size, fill = 0) {
    const b = new Buffer(size);
    if (fill !== 0) b.fill(fill);
    return b;
  }

  static allocUnsafe(size) {
    return new Buffer(size);
  }

  static isBuffer(obj) {
    return Boolean(obj && (obj._isBuffer || obj instanceof Buffer));
  }

  static concat(list, totalLength) {
    if (!Array.isArray(list)) {
      throw new TypeError('"list" argument must be an Array of Buffers');
    }
    if (list.length === 0) return Buffer.alloc(0);
    let len = 0;
    for (const item of list) len += item.length;
    const targetLen = typeof totalLength === 'number' ? totalLength : len;
    const result = Buffer.alloc(targetLen);
    let offset = 0;
    for (const item of list) {
      if (offset >= targetLen) break;
      result.set(item.subarray(0, targetLen - offset), offset);
      offset += item.length;
    }
    return result;
  }

  toString(encoding = 'utf8') {
    const enc = (encoding || 'utf8').toLowerCase();
    if (enc === 'hex') {
      let hex = '';
      for (let i = 0; i < this.length; i++) {
        hex += this[i].toString(16).padStart(2, '0');
      }
      return hex;
    }
    if (enc === 'base64') {
      return bytesToBase64(this);
    }
    if (enc === 'latin1' || enc === 'binary' || enc === 'ascii') {
      let res = '';
      for (let i = 0; i < this.length; i++) {
        res += String.fromCharCode(this[i]);
      }
      return res;
    }
    return bytesToUtf8(this);
  }

  slice(start, end) {
    return new Buffer(this.subarray(start, end));
  }
}

for (const key of ['byteLength', 'from', 'alloc', 'allocUnsafe', 'isBuffer', 'concat']) {
  Object.defineProperty(Buffer, key, { enumerable: true });
}

module.exports = {
  Buffer,
  bytesToBase64,
  base64ToBytes,
  default: Buffer
};
