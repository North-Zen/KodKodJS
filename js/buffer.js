// Built-in node:buffer implementation for KodKodJS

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
  constructor(arg, encoding) {
    if (typeof arg === 'number') {
      super(arg);
    } else if (typeof arg === 'string') {
      const b = utf8ToBytes(arg);
      super(b.buffer, b.byteOffset, b.byteLength);
    } else if (arg instanceof Uint8Array || arg instanceof ArrayBuffer) {
      super(arg);
    } else if (Array.isArray(arg)) {
      super(arg);
    } else {
      super(0);
    }
    this._isBuffer = true;
  }

  static from(value, encoding = 'utf8') {
    if (typeof value === 'string') {
      if (encoding === 'hex') {
        const len = Math.floor(value.length / 2);
        const bytes = new Uint8Array(len);
        for (let i = 0; i < len; i++) {
          bytes[i] = parseInt(value.substr(i * 2, 2), 16);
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
    if (encoding === 'hex') {
      let hex = '';
      for (let i = 0; i < this.length; i++) {
        hex += this[i].toString(16).padStart(2, '0');
      }
      return hex;
    }
    return bytesToUtf8(this);
  }

  slice(start, end) {
    return new Buffer(this.subarray(start, end));
  }
}

module.exports = {
  Buffer,
  default: Buffer
};
