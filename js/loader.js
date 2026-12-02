// KodKodJS CommonJS Module Loader & Node.js Compat
(function(global) {
  // 1. Setup global process
  const envObj = JSON.parse(__kod_get_env() || '{}');
  const argvArr = JSON.parse(__kod_get_argv() || '[]');

  const kodVersion = typeof __kod_version === 'function' ? __kod_version() : '0.0.0';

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
      Promise.resolve().then(() => callback(...args));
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

  class TextDecoder {
    constructor(encoding = 'utf-8', options = {}) {
      this._encoding = 'utf-8';
      this.fatal = !!options.fatal;
      this.ignoreBOM = !!options.ignoreBOM;
    }
    get encoding() { return this._encoding; }
    decode(input, options = {}) {
      if (!input) return '';
      if (global.Buffer) {
        if (global.Buffer.isBuffer(input)) return input.toString('utf8');
        if (input instanceof Uint8Array || ArrayBuffer.isView(input)) {
          return global.Buffer.from(input.buffer, input.byteOffset, input.byteLength).toString('utf8');
        }
        if (input instanceof ArrayBuffer) {
          return global.Buffer.from(input).toString('utf8');
        }
      }
      return String(input);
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

  function resolveFileWithExtensions(base) {
    // 1. Try exact file
    if (__kod_file_exists(base)) {
      const st = typeof __kod_stat_sync === 'function' ? JSON.parse(__kod_stat_sync(base) || '{}') : {};
      if (st.isFile) return base;
    }
    // 2. Try .js, .ts, .tsx, .cts, .json, .node
    if (__kod_file_exists(base + '.js')) return base + '.js';
    if (__kod_file_exists(base + '.ts')) return base + '.ts';
    if (__kod_file_exists(base + '.tsx')) return base + '.tsx';
    if (__kod_file_exists(base + '.cts')) return base + '.cts';
    if (__kod_file_exists(base + '.json')) return base + '.json';
    if (__kod_file_exists(base + '.node')) return base + '.node';

    // 3. Try directory with package.json
    const pkgPath = base + '/package.json';
    if (__kod_file_exists(pkgPath)) {
      try {
        const pkgContent = __kod_read_file_sync(pkgPath);
        if (pkgContent) {
          const pkg = JSON.parse(pkgContent);
          let target = pkg.main;
          if (!target && pkg.exports) {
            if (typeof pkg.exports === 'string') {
              target = pkg.exports;
            } else if (typeof pkg.exports === 'object') {
              if (typeof pkg.exports['.'] === 'string') {
                target = pkg.exports['.'];
              } else if (pkg.exports['.'] && typeof pkg.exports['.'] === 'object') {
                target = pkg.exports['.']['require'] || pkg.exports['.']['default'] || pkg.exports['.']['import'];
              } else if (pkg.exports['require']) {
                target = pkg.exports['require'];
              } else if (pkg.exports['default']) {
                target = pkg.exports['default'];
              }
            }
          }
          if (!target) target = 'index.js';
          const resolved = resolveFileWithExtensions(normalizePath(base + '/' + target));
          if (resolved) return resolved;
        }
      } catch (_) {}
    }

    // 4. Try directory index files
    if (__kod_file_exists(base + '/index.js')) return base + '/index.js';
    if (__kod_file_exists(base + '/index.ts')) return base + '/index.ts';
    if (__kod_file_exists(base + '/index.tsx')) return base + '/index.tsx';
    if (__kod_file_exists(base + '/index.cts')) return base + '/index.cts';
    if (__kod_file_exists(base + '/index.json')) return base + '/index.json';
    if (__kod_file_exists(base + '/index.node')) return base + '/index.node';

    return null;
  }

  function findNodeModulesPackage(startDir, id) {
    let curr = startDir;
    while (true) {
      const candidate = normalizePath(curr + '/node_modules/' + id);
      const resolved = resolveFileWithExtensions(candidate);
      if (resolved) return resolved;

      const parent = dirname(curr);
      if (!parent || parent === curr || parent === '/') break;
      curr = parent;
    }
    return null;
  }

  const moduleCache = Object.create(null);

  function createRequire(currentDir) {
    function require(id) {
      if (typeof id !== 'string') {
        throw new TypeError('The "id" argument must be of type string.');
      }

      // Check builtins
      if (builtins.has(id)) {
        return builtins.get(id);
      }

      let finalPath = null;
      if (id.startsWith('./') || id.startsWith('../') || id.startsWith('/')) {
        const candidate = resolvePath(currentDir, id);
        finalPath = resolveFileWithExtensions(candidate);
      } else {
        // node_modules lookup
        finalPath = findNodeModulesPackage(currentDir, id);
      }

      if (!finalPath) {
        throw new Error(`Cannot find module '${id}' from '${currentDir}'`);
      }

      // Check cache
      if (moduleCache[finalPath]) {
        return moduleCache[finalPath].exports;
      }

      if (finalPath.endsWith('.node')) {
        const module = {
          exports: {},
          id: finalPath,
          filename: finalPath,
          path: dirname(finalPath),
          loaded: false
        };
        moduleCache[finalPath] = module;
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

      const module = {
        exports: {},
        id: finalPath,
        filename: finalPath,
        path: dirname(finalPath),
        loaded: false
      };
      moduleCache[finalPath] = module;

      const fileDir = dirname(finalPath);
      const localRequire = createRequire(fileDir);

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

    require.cache = moduleCache;
    require.resolve = (id) => resolvePath(currentDir, id);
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
    defineBuiltin('assert', __kod_builtin_assert);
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
    return mainRequire(absPath);
  };

})(globalThis);
