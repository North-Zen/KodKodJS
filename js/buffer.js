// Built-in node:buffer implementation for KodKodJS

const b64chars = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
const b64lookup = new Uint8Array(256);
b64lookup.fill(255);
for (let i = 0; i < b64chars.length; i++) {
  b64lookup[b64chars.charCodeAt(i)] = i;
}
b64lookup[45 /* - */] = 62;
b64lookup[95 /* _ */] = 63;

function normalizeEncoding(encoding) {
  if (!encoding) return 'utf8';
  const enc = String(encoding).toLowerCase();
  if (enc === 'utf8' || enc === 'utf-8') return 'utf8';
  if (enc === 'utf16le' || enc === 'utf-16le' || enc === 'ucs2' || enc === 'ucs-2') return 'utf16le';
  if (enc === 'base64') return 'base64';
  if (enc === 'base64url') return 'base64url';
  if (enc === 'hex') return 'hex';
  if (enc === 'latin1' || enc === 'binary') return 'latin1';
  if (enc === 'ascii') return 'ascii';
  return null;
}

function bytesToBase64(bytes, urlSafe = false) {
  let result = '';
  const len = bytes.length;
  const extraBytes = len % 3;
  const mainLen = len - extraBytes;
  const alphabet = urlSafe
    ? 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_'
    : b64chars;

  for (let i = 0; i < mainLen; i += 3) {
    const b0 = bytes[i];
    const b1 = bytes[i + 1];
    const b2 = bytes[i + 2];
    result +=
      alphabet[b0 >> 2] +
      alphabet[((b0 & 3) << 4) | (b1 >> 4)] +
      alphabet[((b1 & 15) << 2) | (b2 >> 6)] +
      alphabet[b2 & 63];
  }

  if (extraBytes === 1) {
    const b0 = bytes[mainLen];
    result += alphabet[b0 >> 2] + alphabet[(b0 & 3) << 4] + (urlSafe ? '' : '==');
  } else if (extraBytes === 2) {
    const b0 = bytes[mainLen];
    const b1 = bytes[mainLen + 1];
    result +=
      alphabet[b0 >> 2] +
      alphabet[((b0 & 3) << 4) | (b1 >> 4)] +
      alphabet[(b1 & 15) << 2] +
      (urlSafe ? '' : '=');
  }

  return result;
}

function base64ToBytes(b64) {
  let clean = String(b64).replace(/[^A-Za-z0-9+/_-]/g, '');
  const rem = clean.length % 4;
  if (rem === 1) return new Uint8Array(0);
  if (rem === 2) clean += '==';
  else if (rem === 3) clean += '=';

  const len = clean.length;
  if (len === 0) return new Uint8Array(0);

  let placeHolders = 0;
  if (clean.charAt(len - 1) === '=') placeHolders++;
  if (clean.charAt(len - 2) === '=') placeHolders++;

  const byteLen = Math.floor((len * 3) / 4) - placeHolders;
  const bytes = new Uint8Array(Math.max(0, byteLen));

  let cur = 0;
  for (let i = 0; i < len; i += 4) {
    const c0 = b64lookup[clean.charCodeAt(i)];
    const c1 = b64lookup[clean.charCodeAt(i + 1)];
    const raw2 = clean.charCodeAt(i + 2);
    const raw3 = clean.charCodeAt(i + 3);
    const c2 = raw2 === 61 ? 0 : b64lookup[raw2];
    const c3 = raw3 === 61 ? 0 : b64lookup[raw3];
    if (c0 === 255 || c1 === 255 || c2 === 255 || c3 === 255) break;

    if (cur < bytes.length) bytes[cur++] = (c0 << 2) | (c1 >> 4);
    if (cur < bytes.length) bytes[cur++] = ((c1 & 15) << 4) | (c2 >> 2);
    if (cur < bytes.length) bytes[cur++] = ((c2 & 3) << 6) | c3;
  }
  return bytes;
}

function utf8ToBytes(str, maxBytes = Infinity) {
  const bytes = [];
  for (let i = 0; i < str.length; i++) {
    let cp = str.charCodeAt(i);
    if (cp < 0x80) {
      if (bytes.length + 1 > maxBytes) break;
      bytes.push(cp);
    } else if (cp < 0x800) {
      if (bytes.length + 2 > maxBytes) break;
      bytes.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f));
    } else if (cp < 0xd800 || cp >= 0xe000) {
      if (bytes.length + 3 > maxBytes) break;
      bytes.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
    } else if (cp <= 0xdbff && i + 1 < str.length) {
      const low = str.charCodeAt(i + 1);
      if (low >= 0xdc00 && low <= 0xdfff) {
        if (bytes.length + 4 > maxBytes) break;
        i++;
        cp = 0x10000 + (((cp & 0x3ff) << 10) | (low & 0x3ff));
        bytes.push(
          0xf0 | (cp >> 18),
          0x80 | ((cp >> 12) & 0x3f),
          0x80 | ((cp >> 6) & 0x3f),
          0x80 | (cp & 0x3f)
        );
      } else {
        if (bytes.length + 3 > maxBytes) break;
        bytes.push(0xef, 0xbf, 0xbd);
      }
    } else {
      if (bytes.length + 3 > maxBytes) break;
      bytes.push(0xef, 0xbf, 0xbd);
    }
  }
  return new Uint8Array(bytes);
}

// WHATWG / Node UTF-8 decoder: emits U+FFFD (\uFFFD) for maximal invalid subparts.
function bytesToUtf8(bytes) {
  const out = [];
  const len = bytes.length;
  let i = 0;
  while (i < len) {
    const b0 = bytes[i];
    if (b0 < 0x80) {
      out.push(String.fromCharCode(b0));
      i += 1;
      continue;
    }
    if (b0 >= 0xc2 && b0 <= 0xdf) {
      if (i + 1 < len) {
        const b1 = bytes[i + 1];
        if ((b1 & 0xc0) === 0x80) {
          out.push(String.fromCharCode(((b0 & 0x1f) << 6) | (b1 & 0x3f)));
          i += 2;
          continue;
        }
      }
      out.push('\uFFFD');
      i += 1;
      continue;
    }
    if (b0 >= 0xe0 && b0 <= 0xef) {
      if (i + 1 < len) {
        const b1 = bytes[i + 1];
        const b1Valid =
          (b0 === 0xe0 && b1 >= 0xa0 && b1 <= 0xbf) ||
          (b0 === 0xed && b1 >= 0x80 && b1 <= 0x9f) ||
          (b0 !== 0xe0 && b0 !== 0xed && b1 >= 0x80 && b1 <= 0xbf);
        if (b1Valid) {
          if (i + 2 < len) {
            const b2 = bytes[i + 2];
            if ((b2 & 0xc0) === 0x80) {
              const cp = ((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f);
              out.push(String.fromCharCode(cp));
              i += 3;
              continue;
            }
          }
          out.push('\uFFFD');
          i += 2;
          continue;
        }
      }
      out.push('\uFFFD');
      i += 1;
      continue;
    }
    if (b0 >= 0xf0 && b0 <= 0xf4) {
      if (i + 1 < len) {
        const b1 = bytes[i + 1];
        const b1Valid =
          (b0 === 0xf0 && b1 >= 0x90 && b1 <= 0xbf) ||
          (b0 === 0xf4 && b1 >= 0x80 && b1 <= 0x8f) ||
          (b0 >= 0xf1 && b0 <= 0xf3 && b1 >= 0x80 && b1 <= 0xbf);
        if (b1Valid) {
          if (i + 2 < len) {
            const b2 = bytes[i + 2];
            if ((b2 & 0xc0) === 0x80) {
              if (i + 3 < len) {
                const b3 = bytes[i + 3];
                if ((b3 & 0xc0) === 0x80) {
                  const cp =
                    ((b0 & 0x07) << 18) |
                    ((b1 & 0x3f) << 12) |
                    ((b2 & 0x3f) << 6) |
                    (b3 & 0x3f);
                  out.push(String.fromCodePoint(cp));
                  i += 4;
                  continue;
                }
              }
              out.push('\uFFFD');
              i += 3;
              continue;
            }
          }
          out.push('\uFFFD');
          i += 2;
          continue;
        }
      }
      out.push('\uFFFD');
      i += 1;
      continue;
    }
    out.push('\uFFFD');
    i += 1;
  }
  return out.join('');
}

function encodeString(str, encoding = 'utf8', maxBytes = Infinity) {
  const enc = normalizeEncoding(encoding);
  if (enc === null) {
    throw new TypeError(`Unknown encoding: ${encoding}`);
  }
  if (enc === 'utf8') {
    return utf8ToBytes(str, maxBytes);
  }
  if (enc === 'utf16le') {
    const codeUnits = Math.min(str.length, Math.floor(maxBytes / 2));
    const bytes = new Uint8Array(codeUnits * 2);
    for (let i = 0; i < codeUnits; i++) {
      const code = str.charCodeAt(i);
      bytes[i * 2] = code & 0xff;
      bytes[i * 2 + 1] = (code >> 8) & 0xff;
    }
    return bytes;
  }
  if (enc === 'hex') {
    const pairCount = Math.min(Math.floor(str.length / 2), maxBytes);
    const bytes = new Uint8Array(pairCount);
    let len = 0;
    for (let i = 0; i < pairCount; i++) {
      const hi = str.charCodeAt(i * 2);
      const lo = str.charCodeAt(i * 2 + 1);
      const v = parseInt(str.slice(i * 2, i * 2 + 2), 16);
      if (Number.isNaN(v) || hi > 127 || lo > 127) break;
      bytes[len++] = v;
    }
    return len === pairCount ? bytes : bytes.subarray(0, len);
  }
  if (enc === 'base64' || enc === 'base64url') {
    const bytes = base64ToBytes(str);
    return bytes.length > maxBytes ? bytes.subarray(0, maxBytes) : bytes;
  }
  const len = Math.min(str.length, maxBytes);
  const bytes = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    bytes[i] = str.charCodeAt(i) & 0xff;
  }
  return bytes;
}

function decodeBytes(bytes, encoding = 'utf8') {
  const enc = normalizeEncoding(encoding);
  if (enc === null) {
    throw new TypeError(`Unknown encoding: ${encoding}`);
  }
  if (enc === 'utf8') {
    return bytesToUtf8(bytes);
  }
  if (enc === 'hex') {
    let hex = '';
    for (let i = 0; i < bytes.length; i++) {
      hex += bytes[i].toString(16).padStart(2, '0');
    }
    return hex;
  }
  if (enc === 'base64') {
    return bytesToBase64(bytes, false);
  }
  if (enc === 'base64url') {
    return bytesToBase64(bytes, true);
  }
  if (enc === 'utf16le') {
    const pairs = Math.floor(bytes.length / 2);
    let res = '';
    for (let i = 0; i < pairs; i++) {
      res += String.fromCharCode(bytes[i * 2] | (bytes[i * 2 + 1] << 8));
    }
    return res;
  }
  if (enc === 'ascii') {
    let res = '';
    for (let i = 0; i < bytes.length; i++) {
      res += String.fromCharCode(bytes[i] & 0x7f);
    }
    return res;
  }
  let res = '';
  for (let i = 0; i < bytes.length; i++) {
    res += String.fromCharCode(bytes[i]);
  }
  return res;
}

function checkBounds(offset, byteLength, bufLength) {
  if (typeof offset !== 'number' || Number.isNaN(offset) || offset < 0 || offset + byteLength > bufLength) {
    const err = new RangeError(
      `Attempt to access memory outside buffer bounds (offset=${offset}, length=${byteLength}, size=${bufLength})`
    );
    err.code = 'ERR_OUT_OF_RANGE';
    throw err;
  }
}

class Buffer extends Uint8Array {
  constructor(arg, byteOffsetOrEncoding, length) {
    if (typeof arg === 'number') {
      super(arg);
    } else if (typeof arg === 'string') {
      const b = encodeString(arg, byteOffsetOrEncoding || 'utf8');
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

  static isEncoding(encoding) {
    return typeof encoding === 'string' && normalizeEncoding(encoding) !== null;
  }

  static byteLength(string, encoding = 'utf8') {
    if (typeof string !== 'string') {
      if (ArrayBuffer.isView(string) || string instanceof ArrayBuffer) {
        return string.byteLength;
      }
      string = String(string);
    }
    return encodeString(string, encoding).length;
  }

  static from(value, encodingOrOffset = 'utf8', length) {
    if (typeof value === 'string') {
      return new Buffer(encodeString(value, encodingOrOffset));
    }
    if (value instanceof ArrayBuffer) {
      if (typeof encodingOrOffset === 'number' && typeof length === 'number') {
        return new Buffer(value, encodingOrOffset, length);
      }
      if (typeof encodingOrOffset === 'number') {
        return new Buffer(value, encodingOrOffset);
      }
      return new Buffer(value);
    }
    if (value instanceof Uint8Array || ArrayBuffer.isView(value)) {
      const src = new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
      const copy = new Uint8Array(src.byteLength);
      copy.set(src);
      return new Buffer(copy);
    }
    if (Array.isArray(value)) {
      return new Buffer(value);
    }
    return new Buffer(0);
  }

  static alloc(size, fill = 0, encoding = 'utf8') {
    const b = new Buffer(size);
    if (size <= 0 || fill === undefined || fill === 0) return b;
    b.fill(fill, 0, size, encoding);
    return b;
  }

  static allocUnsafe(size) {
    return new Buffer(size);
  }

  static isBuffer(obj) {
    return Boolean(obj && (obj._isBuffer || obj instanceof Buffer));
  }

  static compare(buf1, buf2) {
    if (!Buffer.isBuffer(buf1) && !(buf1 instanceof Uint8Array)) {
      throw new TypeError('Arguments must be Buffers or Uint8Arrays');
    }
    if (!Buffer.isBuffer(buf2) && !(buf2 instanceof Uint8Array)) {
      throw new TypeError('Arguments must be Buffers or Uint8Arrays');
    }
    const len = Math.min(buf1.length, buf2.length);
    for (let i = 0; i < len; i++) {
      if (buf1[i] !== buf2[i]) return buf1[i] < buf2[i] ? -1 : 1;
    }
    if (buf1.length !== buf2.length) return buf1.length < buf2.length ? -1 : 1;
    return 0;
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

  fill(value, offset = 0, end = this.length, encoding = 'utf8') {
    if (typeof offset === 'string') {
      encoding = offset;
      offset = 0;
      end = this.length;
    } else if (typeof end === 'string') {
      encoding = end;
      end = this.length;
    }
    const start = Math.max(0, Math.min(this.length, Number(offset) || 0));
    const stop = Math.max(start, Math.min(this.length, end === undefined ? this.length : Number(end) || 0));
    if (start >= stop) return this;

    if (typeof value === 'number') {
      super.fill(value & 0xff, start, stop);
      return this;
    }
    const fillBytes =
      value instanceof Uint8Array || ArrayBuffer.isView(value)
        ? new Uint8Array(value.buffer, value.byteOffset, value.byteLength)
        : encodeString(String(value), encoding);
    if (fillBytes.length === 0) {
      super.fill(0, start, stop);
      return this;
    }
    for (let i = start; i < stop; i++) {
      this[i] = fillBytes[(i - start) % fillBytes.length];
    }
    return this;
  }

  toString(encoding = 'utf8', start = 0, end = this.length) {
    const s = Math.max(0, Math.min(this.length, Number(start) || 0));
    const e = Math.max(s, Math.min(this.length, end === undefined ? this.length : Number(end) || 0));
    if (s >= e) return '';
    return decodeBytes(this.subarray(s, e), encoding);
  }

  write(string, offset = 0, length = this.length - offset, encoding = 'utf8') {
    if (typeof offset === 'string') {
      encoding = offset;
      offset = 0;
      length = this.length;
    } else if (typeof length === 'string') {
      encoding = length;
      length = this.length - offset;
    }
    offset = Number(offset) || 0;
    if (offset < 0 || offset > this.length) {
      throw new RangeError(`Index out of range: ${offset}`);
    }
    const remaining = this.length - offset;
    const maxLen = Math.min(remaining, Math.max(0, length === undefined ? remaining : Number(length) || 0));
    const encoded = encodeString(String(string), encoding, maxLen);
    this.set(encoded, offset);
    return encoded.length;
  }

  copy(target, targetStart = 0, sourceStart = 0, sourceEnd = this.length) {
    targetStart = Math.max(0, Number(targetStart) || 0);
    sourceStart = Math.max(0, Number(sourceStart) || 0);
    sourceEnd = Math.min(this.length, sourceEnd === undefined ? this.length : Number(sourceEnd) || 0);
    if (sourceEnd <= sourceStart || targetStart >= target.length) return 0;
    const availTarget = target.length - targetStart;
    const actualEnd = Math.min(sourceEnd, sourceStart + availTarget);
    const slice = this.subarray(sourceStart, actualEnd);
    target.set(slice, targetStart);
    return slice.length;
  }

  equals(other) {
    return Buffer.compare(this, other) === 0;
  }

  compare(target, targetStart = 0, targetEnd = target.length, sourceStart = 0, sourceEnd = this.length) {
    const ts = Math.max(0, Number(targetStart) || 0);
    const te = Math.min(target.length, targetEnd === undefined ? target.length : Number(targetEnd) || 0);
    const ss = Math.max(0, Number(sourceStart) || 0);
    const se = Math.min(this.length, sourceEnd === undefined ? this.length : Number(sourceEnd) || 0);
    return Buffer.compare(this.subarray(ss, se), target.subarray(ts, te));
  }

  indexOf(value, byteOffset = 0, encoding = 'utf8') {
    if (typeof byteOffset === 'string') {
      encoding = byteOffset;
      byteOffset = 0;
    }
    let start = Math.trunc(Number(byteOffset) || 0);
    if (start < 0) start = Math.max(0, this.length + start);

    let needle;
    if (typeof value === 'number') {
      needle = new Uint8Array([value & 0xff]);
    } else if (typeof value === 'string') {
      needle = encodeString(value, encoding);
    } else if (value instanceof Uint8Array || ArrayBuffer.isView(value)) {
      needle = new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
    } else {
      return -1;
    }

    if (needle.length === 0) return start <= this.length ? start : this.length;
    if (needle.length > this.length - start) return -1;

    outer: for (let i = start; i <= this.length - needle.length; i++) {
      for (let j = 0; j < needle.length; j++) {
        if (this[i + j] !== needle[j]) continue outer;
      }
      return i;
    }
    return -1;
  }

  includes(value, byteOffset = 0, encoding = 'utf8') {
    return this.indexOf(value, byteOffset, encoding) !== -1;
  }

  lastIndexOf(value, byteOffset = this.length - 1, encoding = 'utf8') {
    if (typeof byteOffset === 'string') {
      encoding = byteOffset;
      byteOffset = this.length - 1;
    }
    let needle;
    if (typeof value === 'number') {
      needle = new Uint8Array([value & 0xff]);
    } else if (typeof value === 'string') {
      needle = encodeString(value, encoding);
    } else if (value instanceof Uint8Array || ArrayBuffer.isView(value)) {
      needle = new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
    } else {
      return -1;
    }

    let start = byteOffset === undefined ? this.length - 1 : Math.trunc(Number(byteOffset) || 0);
    if (start < 0) start = this.length + start;
    if (needle.length === 0) return Math.min(Math.max(0, start), this.length);
    start = Math.min(start, this.length - needle.length);
    outer: for (let i = start; i >= 0; i--) {
      for (let j = 0; j < needle.length; j++) {
        if (this[i + j] !== needle[j]) continue outer;
      }
      return i;
    }
    return -1;
  }

  _dv() {
    return new DataView(this.buffer, this.byteOffset, this.byteLength);
  }

  readUInt8(offset = 0) {
    checkBounds(offset, 1, this.length);
    return this[offset];
  }

  readInt8(offset = 0) {
    checkBounds(offset, 1, this.length);
    return this._dv().getInt8(offset);
  }

  readUInt16LE(offset = 0) {
    checkBounds(offset, 2, this.length);
    return this._dv().getUint16(offset, true);
  }

  readUInt16BE(offset = 0) {
    checkBounds(offset, 2, this.length);
    return this._dv().getUint16(offset, false);
  }

  readInt16LE(offset = 0) {
    checkBounds(offset, 2, this.length);
    return this._dv().getInt16(offset, true);
  }

  readInt16BE(offset = 0) {
    checkBounds(offset, 2, this.length);
    return this._dv().getInt16(offset, false);
  }

  readUInt32LE(offset = 0) {
    checkBounds(offset, 4, this.length);
    return this._dv().getUint32(offset, true);
  }

  readUInt32BE(offset = 0) {
    checkBounds(offset, 4, this.length);
    return this._dv().getUint32(offset, false);
  }

  readInt32LE(offset = 0) {
    checkBounds(offset, 4, this.length);
    return this._dv().getInt32(offset, true);
  }

  readInt32BE(offset = 0) {
    checkBounds(offset, 4, this.length);
    return this._dv().getInt32(offset, false);
  }

  readBigUInt64LE(offset = 0) {
    checkBounds(offset, 8, this.length);
    return this._dv().getBigUint64(offset, true);
  }

  readBigUInt64BE(offset = 0) {
    checkBounds(offset, 8, this.length);
    return this._dv().getBigUint64(offset, false);
  }

  readBigInt64LE(offset = 0) {
    checkBounds(offset, 8, this.length);
    return this._dv().getBigInt64(offset, true);
  }

  readBigInt64BE(offset = 0) {
    checkBounds(offset, 8, this.length);
    return this._dv().getBigInt64(offset, false);
  }

  readFloatLE(offset = 0) {
    checkBounds(offset, 4, this.length);
    return this._dv().getFloat32(offset, true);
  }

  readFloatBE(offset = 0) {
    checkBounds(offset, 4, this.length);
    return this._dv().getFloat32(offset, false);
  }

  readDoubleLE(offset = 0) {
    checkBounds(offset, 8, this.length);
    return this._dv().getFloat64(offset, true);
  }

  readDoubleBE(offset = 0) {
    checkBounds(offset, 8, this.length);
    return this._dv().getFloat64(offset, false);
  }

  readUIntLE(offset, byteLength) {
    checkBounds(offset, byteLength, this.length);
    let val = this[offset];
    let mul = 1;
    let i = 0;
    while (++i < byteLength) {
      mul *= 0x100;
      val += this[offset + i] * mul;
    }
    return val;
  }

  readUIntBE(offset, byteLength) {
    checkBounds(offset, byteLength, this.length);
    let val = this[offset + byteLength - 1];
    let mul = 1;
    let i = byteLength - 1;
    while (i > 0) {
      mul *= 0x100;
      val += this[offset + --i] * mul;
    }
    return val;
  }

  readIntLE(offset, byteLength) {
    let val = this.readUIntLE(offset, byteLength);
    const limit = Math.pow(2, 8 * byteLength - 1);
    if (val >= limit) val -= limit * 2;
    return val;
  }

  readIntBE(offset, byteLength) {
    let val = this.readUIntBE(offset, byteLength);
    const limit = Math.pow(2, 8 * byteLength - 1);
    if (val >= limit) val -= limit * 2;
    return val;
  }

  writeUInt8(value, offset = 0) {
    checkBounds(offset, 1, this.length);
    this[offset] = value & 0xff;
    return offset + 1;
  }

  writeInt8(value, offset = 0) {
    checkBounds(offset, 1, this.length);
    this._dv().setInt8(offset, value);
    return offset + 1;
  }

  writeUInt16LE(value, offset = 0) {
    checkBounds(offset, 2, this.length);
    this._dv().setUint16(offset, value, true);
    return offset + 2;
  }

  writeUInt16BE(value, offset = 0) {
    checkBounds(offset, 2, this.length);
    this._dv().setUint16(offset, value, false);
    return offset + 2;
  }

  writeInt16LE(value, offset = 0) {
    checkBounds(offset, 2, this.length);
    this._dv().setInt16(offset, value, true);
    return offset + 2;
  }

  writeInt16BE(value, offset = 0) {
    checkBounds(offset, 2, this.length);
    this._dv().setInt16(offset, value, false);
    return offset + 2;
  }

  writeUInt32LE(value, offset = 0) {
    checkBounds(offset, 4, this.length);
    this._dv().setUint32(offset, value, true);
    return offset + 4;
  }

  writeUInt32BE(value, offset = 0) {
    checkBounds(offset, 4, this.length);
    this._dv().setUint32(offset, value, false);
    return offset + 4;
  }

  writeInt32LE(value, offset = 0) {
    checkBounds(offset, 4, this.length);
    this._dv().setInt32(offset, value, true);
    return offset + 4;
  }

  writeInt32BE(value, offset = 0) {
    checkBounds(offset, 4, this.length);
    this._dv().setInt32(offset, value, false);
    return offset + 4;
  }

  writeBigUInt64LE(value, offset = 0) {
    checkBounds(offset, 8, this.length);
    this._dv().setBigUint64(offset, value, true);
    return offset + 8;
  }

  writeBigUInt64BE(value, offset = 0) {
    checkBounds(offset, 8, this.length);
    this._dv().setBigUint64(offset, value, false);
    return offset + 8;
  }

  writeBigInt64LE(value, offset = 0) {
    checkBounds(offset, 8, this.length);
    this._dv().setBigInt64(offset, value, true);
    return offset + 8;
  }

  writeBigInt64BE(value, offset = 0) {
    checkBounds(offset, 8, this.length);
    this._dv().setBigInt64(offset, value, false);
    return offset + 8;
  }

  writeFloatLE(value, offset = 0) {
    checkBounds(offset, 4, this.length);
    this._dv().setFloat32(offset, value, true);
    return offset + 4;
  }

  writeFloatBE(value, offset = 0) {
    checkBounds(offset, 4, this.length);
    this._dv().setFloat32(offset, value, false);
    return offset + 4;
  }

  writeDoubleLE(value, offset = 0) {
    checkBounds(offset, 8, this.length);
    this._dv().setFloat64(offset, value, true);
    return offset + 8;
  }

  writeDoubleBE(value, offset = 0) {
    checkBounds(offset, 8, this.length);
    this._dv().setFloat64(offset, value, false);
    return offset + 8;
  }

  writeUIntLE(value, offset, byteLength) {
    checkBounds(offset, byteLength, this.length);
    let mul = 1;
    let i = 0;
    this[offset] = value & 0xff;
    while (++i < byteLength) {
      mul *= 0x100;
      this[offset + i] = Math.floor(value / mul) & 0xff;
    }
    return offset + byteLength;
  }

  writeUIntBE(value, offset, byteLength) {
    checkBounds(offset, byteLength, this.length);
    let i = byteLength - 1;
    let mul = 1;
    this[offset + i] = value & 0xff;
    while (i > 0) {
      mul *= 0x100;
      this[offset + --i] = Math.floor(value / mul) & 0xff;
    }
    return offset + byteLength;
  }

  writeIntLE(value, offset, byteLength) {
    return this.writeUIntLE(value < 0 ? Math.pow(2, 8 * byteLength) + value : value, offset, byteLength);
  }

  writeIntBE(value, offset, byteLength) {
    return this.writeUIntBE(value < 0 ? Math.pow(2, 8 * byteLength) + value : value, offset, byteLength);
  }

  slice(start, end) {
    return new Buffer(this.subarray(start, end));
  }
}

for (const key of ['byteLength', 'from', 'alloc', 'allocUnsafe', 'isBuffer', 'compare', 'concat', 'isEncoding']) {
  Object.defineProperty(Buffer, key, { enumerable: true });
}

module.exports = {
  Buffer,
  bytesToBase64,
  base64ToBytes,
  default: Buffer
};
