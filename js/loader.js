// KodKodJS CommonJS Module Loader & Node.js Compat
(function(global) {
  // 1. Setup global process
  const envObj = JSON.parse(__kod_get_env() || '{}');
  const argvArr = JSON.parse(__kod_get_argv() || '[]');

  const kodVersion = typeof __kod_version === 'function' ? __kod_version() : '0.0.0';

  const nextTickQueue = [];
  global.__kod_drain_next_ticks = function() {
    while (nextTickQueue.length > 0) {
      const entry = nextTickQueue.shift();
      try {
        entry.cb.apply(undefined, entry.args);
      } catch (err) {
        if (
          global.process &&
          typeof global.process.listenerCount === 'function' &&
          global.process.listenerCount('uncaughtException') > 0
        ) {
          global.process.emit('uncaughtException', err, 'uncaughtException');
        } else {
          throw err;
        }
      }
    }
  };
  global.__kod_has_pending_next_ticks = () => nextTickQueue.length > 0;

  global.process = {
    argv: argvArr,
    env: envObj,
    cwd: () => __kod_cwd(),
    pid: typeof __kod_pid === 'function' ? __kod_pid() : 0,
    exit: (code = 0) => __kod_exit(Number(code) || 0),
    platform: typeof __kod_platform === 'function' ? __kod_platform() : 'linux',
    arch: typeof __kod_arch === 'function' ? __kod_arch() : 'x64',
    version: 'v' + kodVersion,
    versions: {
      kod: kodVersion,
      spidermonkey: '153.8.0'
    },
    isWorker: !!envObj.KOD_WORKER_CHILD,
    workerId: envObj.KOD_WORKER_ID !== undefined ? Number(envObj.KOD_WORKER_ID) : null,
    nextTick: function(callback, ...args) {
      if (typeof callback !== 'function') {
        throw new TypeError('The "callback" argument must be of type function');
      }
      nextTickQueue.push({ cb: callback, args });
    },
    dlopen: function(module, filename) {
      if (!module || typeof module !== 'object') {
        throw new TypeError('module must be an object');
      }
      if (typeof filename !== 'string') {
        throw new TypeError('filename must be a string');
      }
      if (!module.exports || typeof module.exports !== 'object') {
        module.exports = {};
      }
      if (typeof __kod_dlopen !== 'function') {
        throw new Error('Native addon loading (__kod_dlopen) is not available');
      }
      const res = __kod_dlopen(filename, module.exports);
      if (res !== undefined && res !== null) {
        module.exports = res;
      }
      return module.exports;
    },
    tuner: {
      getMetrics: () => {
        try {
          return typeof __kod_tuner_get_metrics === 'function' ? JSON.parse(__kod_tuner_get_metrics()) : {};
        } catch (_) {
          return {};
        }
      }
    }
  };

  // WHATWG TextEncoder & TextDecoder
  class TextEncoder {
    get encoding() { return 'utf-8'; }
    encode(input = '') {
      const buf = global.Buffer ? global.Buffer.from(String(input), 'utf8') : new Uint8Array();
      return new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
    }
    encodeInto(source, destination) {
      const encoded = this.encode(source);
      const written = Math.min(encoded.length, destination.length);
      destination.set(encoded.subarray(0, written));
      return { read: source.length, written };
    }
  }

  function normalizeTextDecoderEncoding(label) {
    const norm = String(label === undefined ? 'utf-8' : label).trim().toLowerCase();
    if (
      norm === 'utf-8' ||
      norm === 'utf8' ||
      norm === 'unicode-1-1-utf-8' ||
      norm === 'unicode11utf8' ||
      norm === 'unicode20utf8' ||
      norm === 'x-unicode20utf8'
    ) {
      return 'utf-8';
    }
    if (
      norm === 'latin1' ||
      norm === 'iso-8859-1' ||
      norm === 'iso8859-1' ||
      norm === 'iso88591' ||
      norm === 'iso_8859-1' ||
      norm === 'iso_8859-1:1987' ||
      norm === 'l1' ||
      norm === 'ascii' ||
      norm === 'us-ascii' ||
      norm === 'windows-1252' ||
      norm === 'cp1252' ||
      norm === 'x-cp1252'
    ) {
      return 'windows-1252';
    }
    if (
      norm === 'utf-16le' ||
      norm === 'utf-16' ||
      norm === 'ucs-2' ||
      norm === 'ucs2' ||
      norm === 'unicode' ||
      norm === 'unicodefffe'
    ) {
      return 'utf-16le';
    }
    if (norm === 'utf-16be' || norm === 'unicodefeff') {
      return 'utf-16be';
    }
    const err = new RangeError(`The "${label}" encoding is not supported`);
    err.code = 'ERR_ENCODING_NOT_SUPPORTED';
    throw err;
  }

  function makeInvalidEncodedDataError(enc) {
    const err = new TypeError(`The encoded data was not valid for encoding ${enc}`);
    err.code = 'ERR_ENCODING_INVALID_ENCODED_DATA';
    return err;
  }

  function toDecoderBytes(input) {
    if (input === undefined || input === null) return new Uint8Array(0);
    if (input instanceof Uint8Array) return input;
    if (ArrayBuffer.isView(input)) {
      return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
    }
    if (input instanceof ArrayBuffer) {
      return new Uint8Array(input);
    }
    throw new TypeError('The "input" argument must be an instance of ArrayBuffer or ArrayBufferView.');
  }

  function decodeUtf8Bytes(bytes, fatal, stream) {
    let out = '';
    let i = 0;
    const len = bytes.length;
    while (i < len) {
      const b0 = bytes[i];
      if (b0 <= 0x7f) {
        out += String.fromCharCode(b0);
        i++;
        continue;
      }
      if (b0 >= 0xc2 && b0 <= 0xdf) {
        if (i + 1 >= len) {
          if (stream) return { text: out, pending: bytes.slice(i) };
          if (fatal) throw makeInvalidEncodedDataError('utf-8');
          out += '\ufffd';
          i++;
          continue;
        }
        const b1 = bytes[i + 1];
        if (b1 < 0x80 || b1 > 0xbf) {
          if (fatal) throw makeInvalidEncodedDataError('utf-8');
          out += '\ufffd';
          i++;
          continue;
        }
        out += String.fromCharCode(((b0 & 0x1f) << 6) | (b1 & 0x3f));
        i += 2;
        continue;
      }
      if (b0 >= 0xe0 && b0 <= 0xef) {
        const minB1 = b0 === 0xe0 ? 0xa0 : 0x80;
        const maxB1 = b0 === 0xed ? 0x9f : 0xbf;
        if (i + 1 >= len) {
          if (stream) return { text: out, pending: bytes.slice(i) };
          if (fatal) throw makeInvalidEncodedDataError('utf-8');
          out += '\ufffd';
          i++;
          continue;
        }
        const b1 = bytes[i + 1];
        if (b1 < minB1 || b1 > maxB1) {
          if (fatal) throw makeInvalidEncodedDataError('utf-8');
          out += '\ufffd';
          i++;
          continue;
        }
        if (i + 2 >= len) {
          if (stream) return { text: out, pending: bytes.slice(i) };
          if (fatal) throw makeInvalidEncodedDataError('utf-8');
          out += '\ufffd';
          i += 2;
          continue;
        }
        const b2 = bytes[i + 2];
        if (b2 < 0x80 || b2 > 0xbf) {
          if (fatal) throw makeInvalidEncodedDataError('utf-8');
          out += '\ufffd';
          i += 2;
          continue;
        }
        out += String.fromCharCode(((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f));
        i += 3;
        continue;
      }
      if (b0 >= 0xf0 && b0 <= 0xf4) {
        const minB1 = b0 === 0xf0 ? 0x90 : 0x80;
        const maxB1 = b0 === 0xf4 ? 0x8f : 0xbf;
        if (i + 1 >= len) {
          if (stream) return { text: out, pending: bytes.slice(i) };
          if (fatal) throw makeInvalidEncodedDataError('utf-8');
          out += '\ufffd';
          i++;
          continue;
        }
        const b1 = bytes[i + 1];
        if (b1 < minB1 || b1 > maxB1) {
          if (fatal) throw makeInvalidEncodedDataError('utf-8');
          out += '\ufffd';
          i++;
          continue;
        }
        if (i + 2 >= len) {
          if (stream) return { text: out, pending: bytes.slice(i) };
          if (fatal) throw makeInvalidEncodedDataError('utf-8');
          out += '\ufffd';
          i += 2;
          continue;
        }
        const b2 = bytes[i + 2];
        if (b2 < 0x80 || b2 > 0xbf) {
          if (fatal) throw makeInvalidEncodedDataError('utf-8');
          out += '\ufffd';
          i += 2;
          continue;
        }
        if (i + 3 >= len) {
          if (stream) return { text: out, pending: bytes.slice(i) };
          if (fatal) throw makeInvalidEncodedDataError('utf-8');
          out += '\ufffd';
          i += 3;
          continue;
        }
        const b3 = bytes[i + 3];
        if (b3 < 0x80 || b3 > 0xbf) {
          if (fatal) throw makeInvalidEncodedDataError('utf-8');
          out += '\ufffd';
          i += 3;
          continue;
        }
        const cp = ((b0 & 0x07) << 18) | ((b1 & 0x3f) << 12) | ((b2 & 0x3f) << 6) | (b3 & 0x3f);
        out += String.fromCodePoint(cp);
        i += 4;
        continue;
      }
      if (fatal) throw makeInvalidEncodedDataError('utf-8');
      out += '\ufffd';
      i++;
    }
    return { text: out, pending: null };
  }

  function decodeUtf16Bytes(bytes, bigEndian, fatal, stream) {
    const enc = bigEndian ? 'utf-16be' : 'utf-16le';
    const usable = bytes.length - (bytes.length % 2);
    let out = '';
    for (let i = 0; i < usable; i += 2) {
      const code = bigEndian
        ? ((bytes[i] << 8) | bytes[i + 1])
        : (bytes[i] | (bytes[i + 1] << 8));
      if (code >= 0xd800 && code <= 0xdbff) {
        if (i + 3 < usable) {
          const low = bigEndian
            ? ((bytes[i + 2] << 8) | bytes[i + 3])
            : (bytes[i + 2] | (bytes[i + 3] << 8));
          if (low >= 0xdc00 && low <= 0xdfff) {
            out += String.fromCharCode(code, low);
            i += 2;
            continue;
          }
        } else if (stream && i + 2 === usable) {
          return { text: out, pending: bytes.slice(i) };
        }
        if (fatal) throw makeInvalidEncodedDataError(enc);
        out += '\ufffd';
      } else if (code >= 0xdc00 && code <= 0xdfff) {
        if (fatal) throw makeInvalidEncodedDataError(enc);
        out += '\ufffd';
      } else {
        out += String.fromCharCode(code);
      }
    }
    let pending = null;
    if (usable < bytes.length) {
      if (stream) {
        pending = bytes.slice(usable);
      } else {
        if (fatal) throw makeInvalidEncodedDataError(enc);
        out += '\ufffd';
      }
    }
    return { text: out, pending };
  }

  class TextDecoder {
    constructor(encoding = 'utf-8', options = {}) {
      this._encoding = normalizeTextDecoderEncoding(encoding);
      const opts = options && typeof options === 'object' ? options : {};
      this.fatal = !!opts.fatal;
      this.ignoreBOM = !!opts.ignoreBOM;
      this._bomSeen = false;
      this._pending = null;
    }
    get encoding() { return this._encoding; }
    decode(input, options = {}) {
      const stream = !!(options && options.stream);
      let bytes = toDecoderBytes(input);
      if (this._pending && this._pending.length > 0) {
        const merged = new Uint8Array(this._pending.length + bytes.length);
        merged.set(this._pending, 0);
        merged.set(bytes, this._pending.length);
        bytes = merged;
        this._pending = null;
      }

      if (!this.ignoreBOM && !this._bomSeen) {
        if (this._encoding === 'utf-8') {
          if (stream && bytes.length > 0 && bytes.length < 3 && (bytes[0] === 0xef && (bytes.length === 1 || bytes[1] === 0xbb))) {
            this._pending = bytes.slice();
            return '';
          }
          if (bytes.length >= 3 && bytes[0] === 0xef && bytes[1] === 0xbb && bytes[2] === 0xbf) {
            bytes = bytes.subarray(3);
          }
        } else if (this._encoding === 'utf-16le') {
          if (stream && bytes.length === 1 && bytes[0] === 0xff) {
            this._pending = bytes.slice();
            return '';
          }
          if (bytes.length >= 2 && bytes[0] === 0xff && bytes[1] === 0xfe) {
            bytes = bytes.subarray(2);
          }
        } else if (this._encoding === 'utf-16be') {
          if (stream && bytes.length === 1 && bytes[0] === 0xfe) {
            this._pending = bytes.slice();
            return '';
          }
          if (bytes.length >= 2 && bytes[0] === 0xfe && bytes[1] === 0xff) {
            bytes = bytes.subarray(2);
          }
        }
        if (bytes.length > 0) this._bomSeen = true;
      }

      let resultText = '';
      if (this._encoding === 'utf-8') {
        const res = decodeUtf8Bytes(bytes, this.fatal, stream);
        resultText = res.text;
        this._pending = res.pending;
      } else if (this._encoding === 'windows-1252') {
        for (let i = 0; i < bytes.length; i++) {
          resultText += String.fromCharCode(bytes[i]);
        }
      } else {
        const res = decodeUtf16Bytes(bytes, this._encoding === 'utf-16be', this.fatal, stream);
        resultText = res.text;
        this._pending = res.pending;
      }

      if (!stream) {
        this._bomSeen = false;
        this._pending = null;
      }
      return resultText;
    }
  }

  global.TextEncoder = TextEncoder;
  global.TextDecoder = TextDecoder;

  global.queueMicrotask = function(callback) {
    if (typeof callback !== 'function') {
      throw new TypeError('The "callback" argument must be of type function');
    }
    Promise.resolve().then(callback);
  };

  // V8 CallSite shim for Error.captureStackTrace and Error.prepareStackTrace
  function resolveMappedLocation(file, line, col) {
    if (file && line > 0 && typeof __kod_resolve_ts_location === 'function') {
      const mapped = __kod_resolve_ts_location(file, line, col || 1);
      if (mapped) {
        const colon = mapped.indexOf(':');
        if (colon !== -1) {
          return [Number(mapped.slice(0, colon)) || line, Number(mapped.slice(colon + 1)) || col];
        }
      }
    }
    return [line, col];
  }

  class CallSite {
    constructor(fnName, file, line, col) {
      this._fn = fnName || '';
      this._file = file || '';
      const ln = Number(line) || 0;
      const cl = Number(col) || 0;
      const [mappedLine, mappedCol] = resolveMappedLocation(this._file, ln, cl);
      this._line = mappedLine;
      this._col = mappedCol;
    }
    getFileName() { return this._file; }
    getLineNumber() { return this._line; }
    getColumnNumber() { return this._col; }
    getFunctionName() { return this._fn; }
    getMethodName() { return this._fn; }
    getTypeName() { return null; }
    isNative() { return false; }
    isToplevel() { return false; }
    isEval() { return false; }
    toString() { return `${this._fn} (${this._file}:${this._line}:${this._col})`; }
  }

  function parseSpiderMonkeyStack(rawStack) {
    if (typeof rawStack !== 'string') return [];
    const lines = rawStack.split('\n');
    const sites = [];
    for (const line of lines) {
      const trimmed = line.trim();
      if (!trimmed) continue;
      const atIdx = trimmed.lastIndexOf('@');
      let fn = '';
      let loc = trimmed;
      if (atIdx !== -1) {
        fn = trimmed.slice(0, atIdx);
        loc = trimmed.slice(atIdx + 1);
      }
      const lastColon = loc.lastIndexOf(':');
      let col = 0;
      let lineNum = 0;
      let file = loc;
      if (lastColon !== -1) {
        col = loc.slice(lastColon + 1);
        const secondColon = loc.lastIndexOf(':', lastColon - 1);
        if (secondColon !== -1) {
          lineNum = loc.slice(secondColon + 1, lastColon);
          file = loc.slice(0, secondColon);
        }
      }
      sites.push(new CallSite(fn, file, lineNum, col));
    }
    return sites;
  }

  const origStackDesc = Object.getOwnPropertyDescriptor(Error.prototype, 'stack');
  function mapStackString(raw) {
    if (typeof raw !== 'string' || typeof __kod_resolve_ts_location !== 'function') return raw;
    return raw.split('\n').map((line) => {
      const atIdx = line.lastIndexOf('@');
      if (atIdx === -1) return line;
      const fn = line.slice(0, atIdx);
      const loc = line.slice(atIdx + 1);
      const lastColon = loc.lastIndexOf(':');
      if (lastColon === -1) return line;
      const secondColon = loc.lastIndexOf(':', lastColon - 1);
      if (secondColon === -1) return line;
      const file = loc.slice(0, secondColon);
      const lineNum = Number(loc.slice(secondColon + 1, lastColon));
      const colNum = Number(loc.slice(lastColon + 1));
      if (!file || !(lineNum > 0)) return line;
      const mapped = __kod_resolve_ts_location(file, lineNum, colNum || 1);
      if (!mapped) return line;
      return `${fn}@${file}:${mapped}`;
    }).join('\n');
  }

  if (origStackDesc && typeof origStackDesc.get === 'function') {
    Object.defineProperty(Error.prototype, 'stack', {
      configurable: true,
      enumerable: false,
      get() {
        const raw = origStackDesc.get.call(this);
        return mapStackString(raw);
      },
      set(val) {
        if (typeof origStackDesc.set === 'function') {
          origStackDesc.set.call(this, val);
        } else {
          Object.defineProperty(this, 'stack', {
            value: val,
            writable: true,
            configurable: true,
            enumerable: false,
          });
        }
      }
    });
  }

  if (typeof Error.stackTraceLimit === 'undefined') {
    Error.stackTraceLimit = 10;
  }

  Error.captureStackTrace = function(targetObject, constructorOpt) {
    const dummy = new Error();
    let computedStack = null;

    Object.defineProperty(targetObject, 'stack', {
      configurable: true,
      enumerable: false,
      get() {
        if (computedStack !== null) return computedStack;
        if (typeof Error.prepareStackTrace === 'function') {
          const rawUnmapped = origStackDesc && typeof origStackDesc.get === 'function'
            ? origStackDesc.get.call(dummy)
            : dummy.stack;
          const sites = parseSpiderMonkeyStack(rawUnmapped);
          computedStack = Error.prepareStackTrace(targetObject, sites);
          return computedStack;
        }
        computedStack = dummy.stack;
        return computedStack;
      },
      set(val) {
        computedStack = val;
      }
    });
  };

  // 2. Builtin modules table
  const builtins = new Map();

  // Helper to load a built-in module from source
  function defineBuiltin(name, source) {
    const module = { exports: {}, id: name, filename: `node:${name}`, loaded: false };
    const fn = new Function('exports', 'require', 'module', '__filename', '__dirname', source);
    fn(module.exports, global.require, module, module.filename, '');
    module.loaded = true;
    builtins.set(name, module.exports);
    builtins.set(`node:${name}`, module.exports);
    return module.exports;
  }

  // Path utilities for the loader (POSIX + Windows absolute paths)
  function isSep(code) {
    return code === 47 /* / */ || code === 92 /* \ */;
  }

  function isAbsolutePath(p) {
    if (!p || p.length === 0) return false;
    const c0 = p.charCodeAt(0);
    if (isSep(c0)) return true;
    return (
      p.length >= 3 &&
      ((c0 >= 65 && c0 <= 90) || (c0 >= 97 && c0 <= 122)) &&
      p.charCodeAt(1) === 58 &&
      isSep(p.charCodeAt(2))
    );
  }

  function splitLoaderRoot(p) {
    if (p.length >= 2 && isSep(p.charCodeAt(0)) && isSep(p.charCodeAt(1))) {
      const rest = p.slice(2).split(/[\\/]/).filter(Boolean);
      if (rest.length >= 2) {
        return {
          root: `\\\\${rest[0]}\\${rest[1]}\\`,
          rest: rest.slice(2).join('/'),
          sep: '\\'
        };
      }
    }
    if (
      p.length >= 3 &&
      ((p.charCodeAt(0) >= 65 && p.charCodeAt(0) <= 90) ||
        (p.charCodeAt(0) >= 97 && p.charCodeAt(0) <= 122)) &&
      p.charCodeAt(1) === 58 &&
      isSep(p.charCodeAt(2))
    ) {
      return {
        root: `${p.slice(0, 2)}\\`,
        rest: p.slice(3),
        sep: '\\'
      };
    }
    if (p.length > 0 && isSep(p.charCodeAt(0))) {
      return {
        root: p[0],
        rest: p.slice(1),
        sep: p[0]
      };
    }
    const defaultSep = typeof process !== 'undefined' && process.platform === 'win32' ? '\\' : '/';
    return { root: '', rest: p, sep: defaultSep };
  }

  function dirname(p) {
    if (!p || p.length === 0) return '.';
    const { root } = splitLoaderRoot(p);
    let end = -1;
    let matchedSep = true;
    for (let i = p.length - 1; i >= root.length; --i) {
      if (isSep(p.charCodeAt(i))) {
        if (!matchedSep) {
          end = i;
          break;
        }
      } else {
        matchedSep = false;
      }
    }
    if (end === -1) return root || '.';
    if (end < root.length) return root;
    return p.slice(0, end);
  }

  function resolvePath(baseDir, relative) {
    if (isAbsolutePath(relative)) return normalizePath(relative);
    const sep = baseDir.includes('\\') && !baseDir.includes('/') ? '\\' : '/';
    return normalizePath(baseDir + sep + relative);
  }

  function normalizePath(p) {
    const { root, rest, sep } = splitLoaderRoot(p);
    const parts = rest.split(/[\\/]/);
    const res = [];
    for (const part of parts) {
      if (!part || part === '.') continue;
      if (part === '..') {
        if (res.length > 0 && res[res.length - 1] !== '..') {
          res.pop();
        } else if (!root) {
          res.push('..');
        }
      } else {
        res.push(part);
      }
    }
    return root + res.join(sep);
  }

  function isExistingFile(pathStr) {
    if (!__kod_file_exists(pathStr)) return false;
    const st = typeof __kod_stat_sync === 'function' ? JSON.parse(__kod_stat_sync(pathStr) || '{}') : {};
    return !!st.isFile;
  }

  function matchExportConditions(target, conditions) {
    if (target === null || target === undefined) return null;
    if (typeof target === 'string') return target;
    if (Array.isArray(target)) {
      for (const item of target) {
        const matched = matchExportConditions(item, conditions);
        if (matched !== null) return matched;
      }
      return null;
    }
    if (typeof target === 'object') {
      for (const key of Object.keys(target)) {
        if (key === 'default' || conditions.includes(key)) {
          const matched = matchExportConditions(target[key], conditions);
          if (matched !== null) return matched;
        }
      }
    }
    return null;
  }

  function resolvePackageExports(exportsField, subpath, conditions) {
    if (exportsField === null || exportsField === undefined) return undefined;
    if (typeof exportsField === 'string' || Array.isArray(exportsField)) {
      return subpath === '.' ? matchExportConditions(exportsField, conditions) : null;
    }
    if (typeof exportsField !== 'object') return null;

    const keys = Object.keys(exportsField);
    const hasSubpathKeys = keys.some(k => k.startsWith('.'));
    if (!hasSubpathKeys) {
      return subpath === '.' ? matchExportConditions(exportsField, conditions) : null;
    }

    if (Object.prototype.hasOwnProperty.call(exportsField, subpath)) {
      return matchExportConditions(exportsField[subpath], conditions);
    }

    let bestPattern = null;
    let bestStarMatch = '';
    for (const key of keys) {
      const starIdx = key.indexOf('*');
      if (starIdx === -1) continue;
      const prefix = key.slice(0, starIdx);
      const suffix = key.slice(starIdx + 1);
      if (
        subpath.length >= prefix.length + suffix.length &&
        subpath.startsWith(prefix) &&
        subpath.endsWith(suffix)
      ) {
        if (
          !bestPattern ||
          prefix.length > bestPattern.prefix.length ||
          (prefix.length === bestPattern.prefix.length && suffix.length > bestPattern.suffix.length)
        ) {
          bestPattern = { key, prefix, suffix };
          bestStarMatch = subpath.slice(prefix.length, subpath.length - suffix.length);
        }
      }
    }
    if (bestPattern) {
      const matched = matchExportConditions(exportsField[bestPattern.key], conditions);
      if (typeof matched === 'string') {
        return matched.replace(/\*/g, bestStarMatch);
      }
    }
    return null;
  }

  function resolveFileWithExtensions(base) {
    // 1. Try exact file
    if (isExistingFile(base)) return base;
    // 2. Try .js, .ts, .tsx, .cts, .json, .node
    if (isExistingFile(base + '.js')) return base + '.js';
    if (isExistingFile(base + '.ts')) return base + '.ts';
    if (isExistingFile(base + '.tsx')) return base + '.tsx';
    if (isExistingFile(base + '.cts')) return base + '.cts';
    if (isExistingFile(base + '.json')) return base + '.json';
    if (isExistingFile(base + '.node')) return base + '.node';

    // 3. Try directory with package.json (exports takes priority over main; CJS conditions exclude import)
    const pkgPath = base + '/package.json';
    if (isExistingFile(pkgPath)) {
      try {
        const pkgContent = __kod_read_file_sync(pkgPath);
        if (pkgContent) {
          const pkg = JSON.parse(pkgContent);
          if (pkg.exports !== undefined && pkg.exports !== null) {
            const exportedTarget = resolvePackageExports(pkg.exports, '.', ['node', 'require', 'default']);
            if (typeof exportedTarget === 'string' && exportedTarget.startsWith('./')) {
              const cand = normalizePath(base + '/' + exportedTarget);
              if (isExistingFile(cand)) return cand;
              const resolved = resolveFileWithExtensions(cand);
              if (resolved) return resolved;
            }
            return null;
          }
          const target = typeof pkg.main === 'string' && pkg.main.length > 0 ? pkg.main : 'index.js';
          const resolved = resolveFileWithExtensions(normalizePath(base + '/' + target));
          if (resolved) return resolved;
        }
      } catch (_) {}
    }

    // 4. Try directory index files
    if (isExistingFile(base + '/index.js')) return base + '/index.js';
    if (isExistingFile(base + '/index.ts')) return base + '/index.ts';
    if (isExistingFile(base + '/index.tsx')) return base + '/index.tsx';
    if (isExistingFile(base + '/index.cts')) return base + '/index.cts';
    if (isExistingFile(base + '/index.json')) return base + '/index.json';
    if (isExistingFile(base + '/index.node')) return base + '/index.node';

    return null;
  }

  function parsePackageSpecifier(id) {
    if (!id || id.startsWith('/') || id.startsWith('.')) return null;
    if (id.startsWith('@')) {
      const parts = id.split('/');
      if (parts.length < 2 || !parts[1]) return null;
      const pkgName = parts[0] + '/' + parts[1];
      const subpath = parts.length > 2 ? './' + parts.slice(2).join('/') : '.';
      return { pkgName, subpath };
    }
    const slash = id.indexOf('/');
    const pkgName = slash === -1 ? id : id.slice(0, slash);
    const subpath = slash === -1 ? '.' : './' + id.slice(slash + 1);
    return { pkgName, subpath };
  }

  function findNodeModulesPackageInDir(nmDir, id) {
    const parsed = parsePackageSpecifier(id);
    if (parsed) {
      const pkgDir = normalizePath(nmDir + '/' + parsed.pkgName);
      const pkgJsonPath = pkgDir + '/package.json';
      if (isExistingFile(pkgJsonPath)) {
        try {
          const pkgContent = __kod_read_file_sync(pkgJsonPath);
          const pkg = JSON.parse(pkgContent || '{}');
          if (pkg.exports !== undefined && pkg.exports !== null) {
            const target = resolvePackageExports(pkg.exports, parsed.subpath, ['node', 'require', 'default']);
            if (typeof target === 'string' && target.startsWith('./')) {
              const cand = normalizePath(pkgDir + '/' + target);
              if (isExistingFile(cand)) return { resolved: cand, stop: true };
              const resolved = resolveFileWithExtensions(cand);
              if (resolved) return { resolved, stop: true };
            }
            return { resolved: null, stop: true };
          }
          if (parsed.subpath === '.') {
            if (typeof pkg.main === 'string' && pkg.main.length > 0) {
              const resolved = resolveFileWithExtensions(normalizePath(pkgDir + '/' + pkg.main));
              if (resolved) return { resolved, stop: true };
            }
            const resolved = resolveFileWithExtensions(pkgDir);
            if (resolved) return { resolved, stop: true };
          } else {
            const resolved = resolveFileWithExtensions(normalizePath(pkgDir + '/' + parsed.subpath));
            if (resolved) return { resolved, stop: true };
          }
        } catch (_) {}
      }
    }
    const fallback = resolveFileWithExtensions(normalizePath(nmDir + '/' + id));
    return { resolved: fallback, stop: !!fallback };
  }

  function findNodeModulesPackage(startDir, id) {
    let curr = startDir;
    while (true) {
      const hit = findNodeModulesPackageInDir(normalizePath(curr + '/node_modules'), id);
      if (hit.resolved) return hit.resolved;
      if (hit.stop) return null;

      const parent = dirname(curr);
      if (!parent || parent === curr || parent === '/') break;
      curr = parent;
    }
    return null;
  }

  function isPathLikeSpecifier(id) {
    return (
      id.startsWith('./') ||
      id.startsWith('../') ||
      id.startsWith('.\\') ||
      id.startsWith('..\\') ||
      id === '.' ||
      id === '..' ||
      isAbsolutePath(id)
    );
  }

  function resolveModulePath(currentDir, id, options) {
    if (builtins.has(id)) {
      return id;
    }
    if (options && Array.isArray(options.paths)) {
      for (const searchPath of options.paths) {
        if (typeof searchPath !== 'string') continue;
        if (isPathLikeSpecifier(id)) {
          const resolved = resolveFileWithExtensions(resolvePath(searchPath, id));
          if (resolved) return resolved;
        } else {
          const directHit = findNodeModulesPackageInDir(searchPath, id);
          if (directHit.resolved) return directHit.resolved;
          if (!directHit.stop) {
            const walked = findNodeModulesPackage(searchPath, id);
            if (walked) return walked;
          }
        }
      }
      return null;
    }
    if (isPathLikeSpecifier(id)) {
      return resolveFileWithExtensions(resolvePath(currentDir, id));
    }
    return findNodeModulesPackage(currentDir, id);
  }

  const moduleCache = Object.create(null);
  let mainModule = null;
  global.__kod_set_main_module = (mod) => {
    mainModule = mod;
  };

  function createRequire(currentDir, owningModule = null) {
    function loadModuleById(id, isMain) {
      if (typeof id !== 'string') {
        throw new TypeError('The "id" argument must be of type string.');
      }

      if (builtins.has(id)) {
        return builtins.get(id);
      }

      const finalPath = resolveModulePath(currentDir, id);
      if (!finalPath) {
        const err = new Error(`Cannot find module '${id}' from '${currentDir}'`);
        err.code = 'MODULE_NOT_FOUND';
        throw err;
      }

      // Check cache
      if (moduleCache[finalPath]) {
        const cached = moduleCache[finalPath];
        if (owningModule && Array.isArray(owningModule.children) && !owningModule.children.includes(cached)) {
          owningModule.children.push(cached);
        }
        return cached.exports;
      }

      if (finalPath.endsWith('.node')) {
        const module = {
          exports: {},
          id: finalPath,
          filename: finalPath,
          path: dirname(finalPath),
          loaded: false,
          children: [],
          require: null
        };
        module.require = createRequire(dirname(finalPath), module);
        moduleCache[finalPath] = module;
        if (isMain) mainModule = module;
        if (owningModule && Array.isArray(owningModule.children)) {
          owningModule.children.push(module);
        }
        try {
          global.process.dlopen(module, finalPath);
          module.loaded = true;
          return module.exports;
        } catch (err) {
          delete moduleCache[finalPath];
          throw err;
        }
      }

      // Read file content
      const source = __kod_read_file_sync(finalPath);
      if (source === null || source === undefined) {
        throw new Error(`Failed to read module '${finalPath}'`);
      }

      const fileDir = dirname(finalPath);
      const module = {
        exports: {},
        id: finalPath,
        filename: finalPath,
        path: fileDir,
        loaded: false,
        children: [],
        require: null
      };
      const localRequire = createRequire(fileDir, module);
      module.require = localRequire;
      moduleCache[finalPath] = module;
      if (isMain) mainModule = module;
      if (owningModule && Array.isArray(owningModule.children)) {
        owningModule.children.push(module);
      }

      if (finalPath.endsWith('.json')) {
        try {
          module.exports = JSON.parse(source);
          module.loaded = true;
          return module.exports;
        } catch (err) {
          delete moduleCache[finalPath];
          throw err;
        }
      }

      try {
        let code = source;
        if (
          (finalPath.endsWith('.ts') || finalPath.endsWith('.tsx') || finalPath.endsWith('.cts')) &&
          typeof __kod_transpile_ts === 'function'
        ) {
          code = __kod_transpile_ts(source, finalPath);
        }
        const wrapper = new Function('exports', 'require', 'module', '__filename', '__dirname', code);
        wrapper(module.exports, localRequire, module, finalPath, fileDir);
        module.loaded = true;
      } catch (err) {
        delete moduleCache[finalPath];
        throw err;
      }

      return module.exports;
    }

    function require(id) {
      return loadModuleById(id, false);
    }

    require.cache = moduleCache;
    Object.defineProperty(require, 'main', {
      get: () => mainModule,
      enumerable: true,
      configurable: true
    });
    require.resolve = (id, options) => {
      if (typeof id !== 'string') {
        throw new TypeError('The "id" argument must be of type string.');
      }
      const resolved = resolveModulePath(currentDir, id, options);
      if (!resolved) {
        const err = new Error(`Cannot find module '${id}'`);
        err.code = 'MODULE_NOT_FOUND';
        throw err;
      }
      return resolved;
    };
    require._loadMain = (id) => loadModuleById(id, true);
    return require;
  }

  // Setup initial require
  global.createRequire = createRequire;
  global.require = createRequire(global.process.cwd());

  // Register built-in node:process
  builtins.set('process', global.process);
  builtins.set('node:process', global.process);

  // Register builtins provided by Rust
  if (typeof __kod_builtin_path === 'string') {
    defineBuiltin('path', __kod_builtin_path);
  }
  if (typeof __kod_builtin_events === 'string') {
    const eventsMod = defineBuiltin('events', __kod_builtin_events);
    if (eventsMod) {
      Object.setPrototypeOf(global.process, eventsMod.prototype);
      global.process._events = Object.create(null);
    }
  }
  if (typeof __kod_builtin_fs === 'string') {
    const fsMod = defineBuiltin('fs', __kod_builtin_fs);
    if (fsMod && fsMod.promises) {
      builtins.set('fs/promises', fsMod.promises);
      builtins.set('node:fs/promises', fsMod.promises);
    }
  }
  if (typeof __kod_builtin_buffer === 'string') {
    const bufferMod = defineBuiltin('buffer', __kod_builtin_buffer);
    global.Buffer = bufferMod.Buffer;
    global.btoa = (str) => bufferMod.Buffer.from(String(str), 'binary').toString('base64');
    global.atob = (b64) => bufferMod.Buffer.from(String(b64), 'base64').toString('binary');
  }
  if (typeof __kod_builtin_util === 'string') {
    defineBuiltin('util', __kod_builtin_util);
  }
  if (typeof __kod_builtin_os === 'string') {
    defineBuiltin('os', __kod_builtin_os);
  }
  if (typeof __kod_builtin_stream === 'string') {
    defineBuiltin('stream', __kod_builtin_stream);
  }
  if (typeof __kod_builtin_streams_web === 'string') {
    const streamsWebMod = defineBuiltin('stream/web', __kod_builtin_streams_web);
    if (streamsWebMod) {
      global.ReadableStream = streamsWebMod.ReadableStream;
      global.ReadableStreamDefaultReader = streamsWebMod.ReadableStreamDefaultReader;
      global.ReadableStreamDefaultController = streamsWebMod.ReadableStreamDefaultController;
      global.WritableStream = streamsWebMod.WritableStream;
      global.WritableStreamDefaultWriter = streamsWebMod.WritableStreamDefaultWriter;
      global.WritableStreamDefaultController = streamsWebMod.WritableStreamDefaultController;
      global.TransformStream = streamsWebMod.TransformStream;
      global.TransformStreamDefaultController = streamsWebMod.TransformStreamDefaultController;
      global.CountQueuingStrategy = streamsWebMod.CountQueuingStrategy;
      global.ByteLengthQueuingStrategy = streamsWebMod.ByteLengthQueuingStrategy;
    }
  }
  if (typeof __kod_builtin_http === 'string') {
    defineBuiltin('http', __kod_builtin_http);
  }
  if (typeof __kod_builtin_crypto === 'string') {
    const cryptoMod = defineBuiltin('crypto', __kod_builtin_crypto);
    if (cryptoMod && cryptoMod.webcrypto) {
      global.crypto = cryptoMod.webcrypto;
    }
  }
  if (typeof __kod_builtin_zlib === 'string') {
    defineBuiltin('zlib', __kod_builtin_zlib);
  }
  if (typeof __kod_builtin_dns === 'string') {
    defineBuiltin('dns', __kod_builtin_dns);
  }
  if (typeof __kod_builtin_net === 'string') {
    defineBuiltin('net', __kod_builtin_net);
  }
  if (typeof __kod_builtin_dgram === 'string') {
    defineBuiltin('dgram', __kod_builtin_dgram);
  }
  if (typeof __kod_builtin_tls === 'string') {
    defineBuiltin('tls', __kod_builtin_tls);
  }
  if (typeof __kod_builtin_https === 'string') {
    defineBuiltin('https', __kod_builtin_https);
  }
  if (typeof __kod_builtin_url === 'string') {
    const urlMod = defineBuiltin('url', __kod_builtin_url);
    global.URL = urlMod.URL;
    global.URLSearchParams = urlMod.URLSearchParams;
  }
  if (typeof __kod_builtin_string_decoder === 'string') {
    defineBuiltin('string_decoder', __kod_builtin_string_decoder);
  }
  if (typeof __kod_builtin_querystring === 'string') {
    defineBuiltin('querystring', __kod_builtin_querystring);
  }
  if (typeof __kod_builtin_tty === 'string') {
    defineBuiltin('tty', __kod_builtin_tty);
  }
  if (typeof __kod_builtin_assert === 'string') {
    const assertMod = defineBuiltin('assert', __kod_builtin_assert);
    if (assertMod && assertMod.strict) {
      builtins.set('assert/strict', assertMod.strict);
      builtins.set('node:assert/strict', assertMod.strict);
    }
  }
  if (typeof __kod_builtin_diagnostics_channel === 'string') {
    defineBuiltin('diagnostics_channel', __kod_builtin_diagnostics_channel);
  }
  if (typeof __kod_builtin_child_process === 'string') {
    defineBuiltin('child_process', __kod_builtin_child_process);
  }
  if (typeof __kod_builtin_async_hooks === 'string') {
    defineBuiltin('async_hooks', __kod_builtin_async_hooks);
  }
  if (typeof __kod_builtin_test === 'string') {
    const testMod = defineBuiltin('test', __kod_builtin_test);
    builtins.set('kod:test', testMod);
    builtins.set('bun:test', testMod);
  }
  if (typeof __kod_builtin_web === 'string') {
    const webMod = defineBuiltin('web', __kod_builtin_web);
    if (webMod) {
      global.Event = webMod.Event;
      global.EventTarget = webMod.EventTarget;
      global.AbortController = webMod.AbortController;
      global.AbortSignal = webMod.AbortSignal;
      global.Blob = webMod.Blob;
      global.File = webMod.File;
      global.FormData = webMod.FormData;
      global.Headers = webMod.Headers;
      global.Request = webMod.Request;
      global.Response = webMod.Response;
    }
  }
  if (typeof __kod_builtin_websocket === 'string') {
    const wsMod = defineBuiltin('ws', __kod_builtin_websocket);
    builtins.set('websocket', wsMod);
    builtins.set('kod:ws', wsMod);
    if (wsMod) {
      global.WebSocket = wsMod.WebSocket;
      global.MessageEvent = wsMod.MessageEvent;
      global.CloseEvent = wsMod.CloseEvent;
    }
  }
  if (typeof __kod_builtin_worker_threads === 'string') {
    defineBuiltin('worker_threads', __kod_builtin_worker_threads);
  }
  if (typeof __kod_builtin_sqlite === 'string') {
    const sqliteMod = defineBuiltin('sqlite', __kod_builtin_sqlite);
    builtins.set('kod:sqlite', sqliteMod);
    builtins.set('bun:sqlite', sqliteMod);
  }
  if (typeof __kod_builtin_perf_hooks === 'string') {
    const perfMod = defineBuiltin('perf_hooks', __kod_builtin_perf_hooks);
    if (perfMod && perfMod.performance) {
      global.performance = perfMod.performance;
    }
  }
  if (typeof __kod_builtin_readline === 'string') {
    const rlMod = defineBuiltin('readline', __kod_builtin_readline);
    if (rlMod && rlMod.promises) {
      builtins.set('readline/promises', rlMod.promises);
      builtins.set('node:readline/promises', rlMod.promises);
    }
  }
  if (typeof __kod_builtin_vm === 'string') {
    defineBuiltin('vm', __kod_builtin_vm);
  }
  if (typeof __kod_builtin_cluster === 'string') {
    defineBuiltin('cluster', __kod_builtin_cluster);
  }
  if (typeof __kod_builtin_http2 === 'string') {
    defineBuiltin('http2', __kod_builtin_http2);
  }

  const timersMod = {
    setTimeout: global.setTimeout,
    clearTimeout: global.clearTimeout,
    setInterval: global.setInterval,
    clearInterval: global.clearInterval,
    setImmediate: global.setImmediate,
    clearImmediate: global.clearImmediate,
  };
  builtins.set('timers', timersMod);
  builtins.set('node:timers', timersMod);

  const timersPromisesMod = {
    setTimeout: (delay = 0, value) => new Promise(resolve => global.setTimeout(() => resolve(value), delay)),
    setImmediate: (value) => new Promise(resolve => global.setImmediate(() => resolve(value))),
    setInterval: async function*(delay = 0, value) {
      while (true) {
        await new Promise(resolve => global.setTimeout(resolve, delay));
        yield value;
      }
    }
  };
  builtins.set('timers/promises', timersPromisesMod);
  builtins.set('node:timers/promises', timersPromisesMod);

  // Setup process.stdout, stderr, stdin as real Streams
  const StreamModule = builtins.get('stream');
  if (StreamModule) {
    const encodeStdioChunk = (chunk, encoding) => {
      if (global.Buffer && global.Buffer.isBuffer(chunk)) {
        return chunk;
      }
      if (typeof ArrayBuffer !== 'undefined' && ArrayBuffer.isView(chunk)) {
        return new Uint8Array(chunk.buffer, chunk.byteOffset, chunk.byteLength);
      }
      const str = String(chunk);
      if (
        global.Buffer &&
        typeof encoding === 'string' &&
        encoding !== 'utf8' &&
        encoding !== 'utf-8' &&
        encoding !== 'buffer'
      ) {
        return global.Buffer.from(str, encoding);
      }
      return str;
    };

    const stdoutStream = new StreamModule.Writable({
      write(chunk, encoding, callback) {
        __kod_stdout_write(encodeStdioChunk(chunk, encoding));
        callback(null);
      }
    });
    stdoutStream.isTTY = typeof __kod_isatty === 'function' && __kod_isatty(1) ? true : undefined;
    stdoutStream.fd = 1;
    stdoutStream._isStdio = true;

    const stderrStream = new StreamModule.Writable({
      write(chunk, encoding, callback) {
        __kod_stderr_write(encodeStdioChunk(chunk, encoding));
        callback(null);
      }
    });
    stderrStream.isTTY = typeof __kod_isatty === 'function' && __kod_isatty(2) ? true : undefined;
    stderrStream.fd = 2;
    stderrStream._isStdio = true;

    const stdinStream = new StreamModule.Readable({
      read(size) {
        if (typeof __kod_read_line === 'function') {
          const line = __kod_read_line();
          if (line === null) {
            this.push(null);
          } else {
            this.push(line);
          }
        } else {
          this.push(null);
        }
      }
    });
    stdinStream.isTTY = typeof __kod_isatty === 'function' && __kod_isatty(0) ? true : undefined;
    stdinStream.fd = 0;
    stdinStream._isStdio = true;

    global.process.stdout = stdoutStream;
    global.process.stderr = stderrStream;
    global.process.stdin = stdinStream;
  }

  // Runner for CLI main entrypoint
  global.__kod_run_main = function(mainPath) {
    const absPath = resolvePath(global.process.cwd(), mainPath);
    const mainDir = dirname(absPath);
    const mainRequire = createRequire(mainDir);
    return mainRequire._loadMain(absPath);
  };

})(globalThis);
