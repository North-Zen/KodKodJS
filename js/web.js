// WinterTC / Web Globals for KodKodJS:
// AbortController, AbortSignal, Blob, File, FormData, Headers, Request, Response, Event, EventTarget

const { Buffer } = require('node:buffer');
const { ReadableStream } = require('node:stream/web');

if (typeof globalThis.DOMException === 'undefined') {
  class DOMException extends Error {
    constructor(message = '', name = 'Error') {
      super(message);
      this.name = name;
    }
  }
  globalThis.DOMException = DOMException;
}

class WebEvent {
  constructor(type, eventInitDict = {}) {
    this.type = String(type);
    this.bubbles = Boolean(eventInitDict.bubbles);
    this.cancelable = Boolean(eventInitDict.cancelable);
    this.defaultPrevented = false;
    this.target = null;
    this.currentTarget = null;
    this.timeStamp = Date.now();
  }
  preventDefault() {
    if (this.cancelable) this.defaultPrevented = true;
  }
  stopPropagation() {}
  stopImmediatePropagation() {}
}

class WebEventTarget {
  constructor() {
    this._listeners = new Map();
  }

  addEventListener(type, listener, options = {}) {
    if (typeof listener !== 'function' && (!listener || typeof listener.handleEvent !== 'function')) {
      return;
    }
    const once = typeof options === 'boolean' ? false : Boolean(options && options.once);
    let list = this._listeners.get(type);
    if (!list) {
      list = [];
      this._listeners.set(type, list);
    }
    if (!list.some((item) => item.listener === listener)) {
      list.push({ listener, once });
    }
  }

  removeEventListener(type, listener) {
    const list = this._listeners.get(type);
    if (!list) return;
    const idx = list.findIndex((item) => item.listener === listener);
    if (idx !== -1) list.splice(idx, 1);
  }

  dispatchEvent(event) {
    if (!event || !event.type) return true;
    event.target = this;
    event.currentTarget = this;
    const propHandler = this[`on${event.type}`];
    if (typeof propHandler === 'function') {
      propHandler.call(this, event);
    }
    const list = this._listeners.get(event.type);
    if (list && list.length > 0) {
      for (const item of [...list]) {
        if (item.once) {
          this.removeEventListener(event.type, item.listener);
        }
        if (typeof item.listener === 'function') {
          item.listener.call(this, event);
        } else {
          item.listener.handleEvent(event);
        }
      }
    }
    return !event.defaultPrevented;
  }
}

class AbortSignal extends WebEventTarget {
  constructor() {
    super();
    this._aborted = false;
    this._reason = undefined;
    this.onabort = null;
  }

  get aborted() {
    return this._aborted;
  }

  get reason() {
    return this._reason;
  }

  throwIfAborted() {
    if (this._aborted) {
      throw this._reason;
    }
  }

  _triggerAbort(reason) {
    if (this._aborted) return;
    this._aborted = true;
    this._reason = reason !== undefined ? reason : new globalThis.DOMException('This operation was aborted', 'AbortError');
    this.dispatchEvent(new WebEvent('abort'));
  }

  static abort(reason) {
    const signal = new AbortSignal();
    signal._aborted = true;
    signal._reason = reason !== undefined ? reason : new globalThis.DOMException('This operation was aborted', 'AbortError');
    return signal;
  }

  static timeout(ms) {
    const signal = new AbortSignal();
    const timer = setTimeout(() => {
      signal._triggerAbort(new globalThis.DOMException('The operation timed out.', 'TimeoutError'));
    }, Math.max(0, Number(ms) || 0));
    if (timer && typeof timer.unref === 'function') timer.unref();
    return signal;
  }

  static any(signals) {
    const out = new AbortSignal();
    for (const sig of signals) {
      if (!sig) continue;
      if (sig.aborted) {
        out._aborted = true;
        out._reason = sig.reason;
        return out;
      }
    }
    const onAbort = (ev) => {
      const src = ev && ev.target;
      out._triggerAbort(src ? src.reason : undefined);
    };
    for (const sig of signals) {
      if (sig && typeof sig.addEventListener === 'function') {
        sig.addEventListener('abort', onAbort, { once: true });
      }
    }
    return out;
  }
}

class AbortController {
  constructor() {
    this.signal = new AbortSignal();
  }

  abort(reason) {
    this.signal._triggerAbort(reason);
  }
}

function toUint8Array(part) {
  if (part instanceof Uint8Array) return part;
  if (part instanceof ArrayBuffer) return new Uint8Array(part);
  if (ArrayBuffer.isView(part)) {
    return new Uint8Array(part.buffer, part.byteOffset, part.byteLength);
  }
  if (part instanceof Blob) {
    return part._bytes;
  }
  return new Uint8Array(Buffer.from(String(part), 'utf8'));
}

class Blob {
  constructor(blobParts = [], options = {}) {
    const chunks = [];
    let total = 0;
    if (blobParts && typeof blobParts[Symbol.iterator] === 'function') {
      for (const part of blobParts) {
        const u8 = toUint8Array(part);
        chunks.push(u8);
        total += u8.byteLength;
      }
    }
    const merged = new Uint8Array(total);
    let offset = 0;
    for (const c of chunks) {
      merged.set(c, offset);
      offset += c.byteLength;
    }
    this._bytes = merged;
    this.type = options && options.type ? String(options.type).toLowerCase() : '';
  }

  get size() {
    return this._bytes.byteLength;
  }

  async arrayBuffer() {
    return this._bytes.slice().buffer;
  }

  async bytes() {
    return this._bytes.slice();
  }

  async text() {
    return Buffer.from(this._bytes).toString('utf8');
  }

  slice(start = 0, end = this.size, contentType = '') {
    const len = this.size;
    let relStart = start < 0 ? Math.max(len + start, 0) : Math.min(start, len);
    let relEnd = end < 0 ? Math.max(len + end, 0) : Math.min(end, len);
    if (relEnd < relStart) relEnd = relStart;
    const sliced = this._bytes.slice(relStart, relEnd);
    return new Blob([sliced], { type: String(contentType || '').toLowerCase() });
  }

  stream() {
    const bytes = this._bytes;
    return new ReadableStream({
      start(controller) {
        if (bytes.byteLength > 0) {
          controller.enqueue(bytes.slice());
        }
        controller.close();
      }
    });
  }
}

class File extends Blob {
  constructor(fileBits, fileName, options = {}) {
    super(fileBits, options);
    this.name = String(fileName);
    this.lastModified = options && options.lastModified !== undefined ? Number(options.lastModified) : Date.now();
  }
}

class FormData {
  constructor() {
    this._entries = [];
  }

  _normalizeValue(value, filename) {
    if (value instanceof File) return value;
    if (value instanceof Blob) {
      return new File([value], filename !== undefined ? String(filename) : 'blob', { type: value.type });
    }
    return String(value);
  }

  append(name, value, filename) {
    this._entries.push([String(name), this._normalizeValue(value, filename)]);
  }

  set(name, value, filename) {
    const key = String(name);
    const val = this._normalizeValue(value, filename);
    let replaced = false;
    const next = [];
    for (const [k, v] of this._entries) {
      if (k === key) {
        if (!replaced) {
          next.push([key, val]);
          replaced = true;
        }
      } else {
        next.push([k, v]);
      }
    }
    if (!replaced) next.push([key, val]);
    this._entries = next;
  }

  get(name) {
    const key = String(name);
    for (const [k, v] of this._entries) {
      if (k === key) return v;
    }
    return null;
  }

  getAll(name) {
    const key = String(name);
    const out = [];
    for (const [k, v] of this._entries) {
      if (k === key) out.push(v);
    }
    return out;
  }

  has(name) {
    const key = String(name);
    return this._entries.some(([k]) => k === key);
  }

  delete(name) {
    const key = String(name);
    this._entries = this._entries.filter(([k]) => k !== key);
  }

  *entries() {
    for (const pair of this._entries) {
      yield [pair[0], pair[1]];
    }
  }

  *keys() {
    for (const [k] of this._entries) {
      yield k;
    }
  }

  *values() {
    for (const [, v] of this._entries) {
      yield v;
    }
  }

  forEach(callback, thisArg) {
    for (const [k, v] of this._entries) {
      callback.call(thisArg, v, k, this);
    }
  }

  [Symbol.iterator]() {
    return this.entries();
  }
}

class Headers {
  constructor(init) {
    this._map = new Map();
    this._setCookies = [];
    if (init instanceof Headers) {
      for (const [k, v] of init.entries()) {
        this.append(k, v);
      }
    } else if (Array.isArray(init)) {
      for (const pair of init) {
        if (Array.isArray(pair) && pair.length >= 2) {
          this.append(pair[0], pair[1]);
        }
      }
    } else if (init && typeof init === 'object') {
      for (const [k, v] of Object.entries(init)) {
        if (Array.isArray(v)) {
          for (const item of v) {
            this.append(k, item);
          }
        } else if (v !== undefined) {
          this.set(k, v);
        }
      }
    }
  }

  append(name, value) {
    const key = String(name).toLowerCase();
    const val = String(value);
    if (key === 'set-cookie') {
      this._setCookies.push(val);
    }
    if (this._map.has(key)) {
      this._map.set(key, `${this._map.get(key)}, ${val}`);
    } else {
      this._map.set(key, val);
    }
  }

  set(name, value) {
    const key = String(name).toLowerCase();
    const val = String(value);
    if (key === 'set-cookie') {
      this._setCookies = [val];
    }
    this._map.set(key, val);
  }

  get(name) {
    const v = this._map.get(String(name).toLowerCase());
    return v === undefined ? null : v;
  }

  has(name) {
    return this._map.has(String(name).toLowerCase());
  }

  delete(name) {
    const key = String(name).toLowerCase();
    if (key === 'set-cookie') {
      this._setCookies = [];
    }
    this._map.delete(key);
  }

  getSetCookie() {
    return this._setCookies.slice();
  }

  raw() {
    const obj = {};
    for (const [k, v] of this._map.entries()) {
      obj[k] = v;
    }
    return obj;
  }

  *entries() {
    for (const [k, v] of this._map.entries()) {
      if (k === 'set-cookie') {
        for (const c of this._setCookies) {
          yield ['set-cookie', c];
        }
      } else {
        yield [k, v];
      }
    }
  }

  *keys() {
    for (const k of this._map.keys()) {
      yield k;
    }
  }

  *values() {
    for (const v of this._map.values()) {
      yield v;
    }
  }

  forEach(callback, thisArg) {
    for (const [k, v] of this._map.entries()) {
      callback.call(thisArg, v, k, this);
    }
  }

  [Symbol.iterator]() {
    return this.entries();
  }
}

function normalizeBodyToBuffer(body) {
  if (body === null || body === undefined) return null;
  if (typeof body === 'string') return Buffer.from(body, 'utf8');
  if (Buffer.isBuffer(body)) return body;
  if (body instanceof Uint8Array) return Buffer.from(body);
  if (body instanceof ArrayBuffer) return Buffer.from(new Uint8Array(body));
  if (ArrayBuffer.isView(body)) return Buffer.from(body.buffer, body.byteOffset, body.byteLength);
  if (body instanceof Blob) return Buffer.from(body._bytes);
  if (body instanceof URLSearchParams) return Buffer.from(body.toString(), 'utf8');
  if (body instanceof FormData) {
    const params = new URLSearchParams();
    for (const [k, v] of body.entries()) {
      params.append(k, typeof v === 'string' ? v : v.name || 'blob');
    }
    return Buffer.from(params.toString(), 'utf8');
  }
  return Buffer.from(String(body), 'utf8');
}

class BodyMixin {
  constructor(bodyInput) {
    if (bodyInput && typeof bodyInput.getReader === 'function') {
      this._bodyBuffer = null;
      this._bodyStream = bodyInput;
    } else {
      this._bodyBuffer = normalizeBodyToBuffer(bodyInput);
      this._bodyStream = null;
    }
    this.bodyUsed = false;
  }

  get body() {
    if (this._bodyStream) return this._bodyStream;
    if (this._bodyBuffer === null) return null;
    const buf = this._bodyBuffer;
    this._bodyStream = new ReadableStream({
      start(controller) {
        if (buf.length > 0) {
          controller.enqueue(new Uint8Array(buf));
        }
        controller.close();
      }
    });
    return this._bodyStream;
  }

  _consumeBuffer() {
    if (this.bodyUsed) {
      return Promise.reject(new TypeError('Body has already been consumed'));
    }
    this.bodyUsed = true;
    if (this._bodyStream) {
      const reader = this._bodyStream.getReader();
      const chunks = [];
      const pump = () =>
        reader.read().then(({ done, value }) => {
          if (done) {
            return chunks.length > 0 ? Buffer.concat(chunks) : Buffer.alloc(0);
          }
          if (value !== undefined && value !== null) {
            chunks.push(
              Buffer.isBuffer(value)
                ? value
                : value instanceof Uint8Array
                  ? Buffer.from(value)
                  : Buffer.from(String(value), 'utf8')
            );
          }
          return pump();
        });
      return pump();
    }
    return Promise.resolve(this._bodyBuffer || Buffer.alloc(0));
  }

  text() {
    return this._consumeBuffer().then((buf) => buf.toString('utf8'));
  }

  json() {
    return this.text().then((txt) => JSON.parse(txt));
  }

  arrayBuffer() {
    return this._consumeBuffer().then((buf) => {
      const copy = new Uint8Array(buf.length);
      copy.set(buf);
      return copy.buffer;
    });
  }

  bytes() {
    return this._consumeBuffer().then((buf) => new Uint8Array(buf));
  }

  blob() {
    const type = this.headers ? (this.headers.get('content-type') || '') : '';
    return this._consumeBuffer().then((buf) => new Blob([buf], { type }));
  }
}

class Request extends BodyMixin {
  constructor(input, init = {}) {
    const base = input instanceof Request ? input : null;
    const rawBody = init.body !== undefined ? init.body : (base ? base._bodyBuffer : null);
    super(rawBody);

    this.url = base ? base.url : String(input);
    this.method = (init.method || (base ? base.method : 'GET')).toUpperCase();
    this.headers = new Headers(init.headers !== undefined ? init.headers : (base ? base.headers : undefined));
    this.signal = init.signal !== undefined ? init.signal : (base ? base.signal : null);

    if (init.body instanceof URLSearchParams && !this.headers.has('content-type')) {
      this.headers.set('content-type', 'application/x-www-form-urlencoded;charset=UTF-8');
    } else if (init.body instanceof Blob && init.body.type && !this.headers.has('content-type')) {
      this.headers.set('content-type', init.body.type);
    }
  }

  clone() {
    if (this.bodyUsed) {
      throw new TypeError('Cannot clone a Request whose body is already used');
    }
    let clonedBody = this._bodyBuffer ? Buffer.from(this._bodyBuffer) : undefined;
    if (this._bodyStream && typeof this._bodyStream.tee === 'function') {
      const [s1, s2] = this._bodyStream.tee();
      this._bodyStream = s1;
      clonedBody = s2;
    }
    return new Request(this.url, {
      method: this.method,
      headers: new Headers(this.headers),
      body: clonedBody,
      signal: this.signal
    });
  }
}

class Response extends BodyMixin {
  constructor(body = null, init = {}) {
    super(body);
    this.status = init.status !== undefined ? Number(init.status) : 200;
    this.statusText = init.statusText !== undefined ? String(init.statusText) : 'OK';
    this.ok = this.status >= 200 && this.status < 300;
    this.headers = new Headers(init.headers);
    this.url = init.url ? String(init.url) : '';
    this.type = init.type || 'default';
    this.redirected = Boolean(init.redirected);

    if (typeof body === 'string' && !this.headers.has('content-type')) {
      this.headers.set('content-type', 'text/plain;charset=UTF-8');
    } else if (body instanceof Blob && body.type && !this.headers.has('content-type')) {
      this.headers.set('content-type', body.type);
    }
  }

  clone() {
    if (this.bodyUsed) {
      throw new TypeError('Cannot clone a Response whose body is already used');
    }
    let clonedBody = this._bodyBuffer ? Buffer.from(this._bodyBuffer) : null;
    if (this._bodyStream && typeof this._bodyStream.tee === 'function') {
      const [s1, s2] = this._bodyStream.tee();
      this._bodyStream = s1;
      clonedBody = s2;
    }
    return new Response(clonedBody, {
      status: this.status,
      statusText: this.statusText,
      headers: new Headers(this.headers),
      url: this.url,
      type: this.type,
      redirected: this.redirected
    });
  }

  static json(data, init = {}) {
    const headers = new Headers(init.headers);
    if (!headers.has('content-type')) {
      headers.set('content-type', 'application/json');
    }
    return new Response(JSON.stringify(data), {
      ...init,
      headers
    });
  }

  static error() {
    return new Response(null, { status: 0, statusText: '', type: 'error' });
  }

  static redirect(url, status = 302) {
    return new Response(null, {
      status,
      headers: { location: String(url) }
    });
  }
}

module.exports = {
  Event: WebEvent,
  EventTarget: WebEventTarget,
  AbortController,
  AbortSignal,
  Blob,
  File,
  FormData,
  Headers,
  Request,
  Response
};
