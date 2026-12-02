// Built-in node:child_process implementation for KodKodJS
const EventEmitter = require('node:events');
const { Readable, Writable } = require('node:stream');
const { Buffer } = require('node:buffer');

if (!globalThis.__active_child_processes) {
  globalThis.__active_child_processes = new Map();
}

class ChildProcess extends EventEmitter {
  constructor() {
    super();
    this._childId = null;
    this.pid = undefined;
    this.exitCode = null;
    this.signalCode = null;
    this.killed = false;
    this.connected = false;
    this.spawnargs = [];
    this.spawnfile = '';
    this._ref = true;

    this.stdin = new Writable({
      write: (chunk, encoding, callback) => {
        if (this._childId !== null && typeof __kod_child_write_stdin === 'function') {
          const hex = Buffer.isBuffer(chunk)
            ? chunk.toString('hex')
            : Buffer.from(String(chunk), encoding || 'utf8').toString('hex');
          __kod_child_write_stdin(this._childId, hex);
        }
        callback(null);
      },
      final: (callback) => {
        if (this._childId !== null && typeof __kod_child_end_stdin === 'function') {
          __kod_child_end_stdin(this._childId);
        }
        callback(null);
      },
    });

    this.stdout = new Readable({ read() {} });
    this.stderr = new Readable({ read() {} });
    this.stdio = [this.stdin, this.stdout, this.stderr];
  }

  kill(signal = 'SIGTERM') {
    if (this._childId === null || typeof __kod_child_kill !== 'function') {
      return false;
    }
    const sigStr = typeof signal === 'number' ? String(signal) : String(signal || 'SIGTERM');
    const ok = __kod_child_kill(this._childId, sigStr);
    if (ok) {
      this.killed = true;
    }
    return ok;
  }

  ref() {
    this._ref = true;
    return this;
  }

  unref() {
    this._ref = false;
    return this;
  }
}

function normalizeSpawnArgs(args, options) {
  if (args && !Array.isArray(args)) {
    return [[], args];
  }
  return [Array.isArray(args) ? args.map(String) : [], options || {}];
}

function serializeOptions(options) {
  const opts = {};
  if (options.cwd !== undefined) opts.cwd = String(options.cwd);
  if (options.shell !== undefined) opts.shell = options.shell;
  if (options.timeout !== undefined && Number(options.timeout) > 0) {
    opts.timeout = Number(options.timeout);
  }
  if (options.maxBuffer !== undefined) {
    const mb = Number(options.maxBuffer);
    if (mb === Infinity) {
      opts.maxBuffer = 0;
    } else if (Number.isFinite(mb) && mb >= 0) {
      opts.maxBuffer = mb;
    }
  }
  if (options.killSignal !== undefined) {
    opts.killSignal = String(options.killSignal);
  }
  if (options.env && typeof options.env === 'object') {
    const env = {};
    for (const [k, v] of Object.entries(options.env)) {
      if (v !== undefined && v !== null) {
        env[k] = String(v);
      }
    }
    opts.env = env;
  }
  if (options.input !== undefined && options.input !== null) {
    if (Buffer.isBuffer(options.input)) {
      opts.input_hex = options.input.toString('hex');
    } else if (options.input instanceof Uint8Array) {
      opts.input_hex = Buffer.from(options.input).toString('hex');
    } else {
      opts.input_hex = Buffer.from(String(options.input), options.encoding || 'utf8').toString('hex');
    }
  }
  return JSON.stringify(opts);
}

function decodeOutput(hex, encoding) {
  const buf = hex ? Buffer.from(hex, 'hex') : Buffer.alloc(0);
  if (encoding && encoding !== 'buffer') {
    return buf.toString(encoding);
  }
  return buf;
}

function spawn(command, args, options) {
  const [normArgs, normOpts] = normalizeSpawnArgs(args, options);
  const child = new ChildProcess();
  child.spawnfile = String(command);
  child.spawnargs = [String(command), ...normArgs];

  const raw = __kod_spawn_async(
    String(command),
    JSON.stringify(normArgs),
    serializeOptions(normOpts)
  );
  const info = JSON.parse(raw);
  child._childId = info.id;
  if (info.pid !== null && info.pid !== undefined) {
    child.pid = info.pid;
  }
  globalThis.__active_child_processes.set(info.id, child);
  return child;
}

function runExecHelper(command, args, options, callback) {
  const opts = options || {};
  const encoding = opts.encoding !== undefined ? opts.encoding : 'utf8';
  const maxBuffer = opts.maxBuffer !== undefined ? Number(opts.maxBuffer) : 1024 * 1024;
  const timeoutMs = opts.timeout !== undefined ? Number(opts.timeout) : 0;
  const killSignal = opts.killSignal || 'SIGTERM';
  const child = spawn(command, args, opts);

  const stdoutChunks = [];
  const stderrChunks = [];
  let stdoutLen = 0;
  let stderrLen = 0;
  let spawnErr = null;
  let killedByTimeout = false;
  let killedByMaxBuf = false;
  let timer = null;

  if (Number.isFinite(timeoutMs) && timeoutMs > 0) {
    timer = setTimeout(() => {
      killedByTimeout = true;
      child.kill(killSignal);
    }, timeoutMs);
  }

  child.stdout.on('data', (chunk) => {
    const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
    stdoutLen += buf.length;
    if (Number.isFinite(maxBuffer) && stdoutLen > maxBuffer && !killedByMaxBuf) {
      killedByMaxBuf = true;
      spawnErr = new Error('stdout maxBuffer length exceeded');
      spawnErr.code = 'ERR_CHILD_PROCESS_STDIO_MAXBUFFER';
      child.kill(killSignal);
      return;
    }
    stdoutChunks.push(buf);
  });
  child.stderr.on('data', (chunk) => {
    const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
    stderrLen += buf.length;
    if (Number.isFinite(maxBuffer) && stderrLen > maxBuffer && !killedByMaxBuf) {
      killedByMaxBuf = true;
      spawnErr = new Error('stderr maxBuffer length exceeded');
      spawnErr.code = 'ERR_CHILD_PROCESS_STDIO_MAXBUFFER';
      child.kill(killSignal);
      return;
    }
    stderrChunks.push(buf);
  });
  child.on('error', (err) => {
    if (!spawnErr) spawnErr = err;
  });
  child.on('close', (code, signal) => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    if (typeof callback !== 'function') return;
    const stdoutBuf = Buffer.concat(stdoutChunks);
    const stderrBuf = Buffer.concat(stderrChunks);
    const stdout = encoding && encoding !== 'buffer' ? stdoutBuf.toString(encoding) : stdoutBuf;
    const stderr = encoding && encoding !== 'buffer' ? stderrBuf.toString(encoding) : stderrBuf;

    let err = spawnErr;
    if (!err && (killedByTimeout || code !== 0 || signal)) {
      err = new Error(`Command failed: ${command}`);
      err.code = killedByTimeout ? code : code;
      err.signal = signal;
      err.killed = killedByTimeout || child.killed;
      err.stdout = stdout;
      err.stderr = stderr;
    }
    callback(err, stdout, stderr);
  });

  return child;
}

function exec(command, options, callback) {
  if (typeof options === 'function') {
    callback = options;
    options = {};
  }
  const opts = Object.assign({}, options);
  if (opts.shell === undefined) {
    opts.shell = true;
  }
  return runExecHelper(command, [], opts, callback);
}

function execFile(file, args, options, callback) {
  if (typeof args === 'function') {
    callback = args;
    options = {};
    args = [];
  } else if (args && !Array.isArray(args)) {
    callback = options;
    options = args;
    args = [];
  }
  if (typeof options === 'function') {
    callback = options;
    options = {};
  }
  const opts = Object.assign({}, options);
  if (opts.shell === undefined) {
    opts.shell = false;
  }
  return runExecHelper(file, args || [], opts, callback);
}

function spawnSync(command, args, options) {
  const [normArgs, normOpts] = normalizeSpawnArgs(args, options);
  const raw = __kod_spawn_sync(
    String(command),
    JSON.stringify(normArgs),
    serializeOptions(normOpts)
  );
  const res = JSON.parse(raw);
  const stdout = decodeOutput(res.stdout_hex, normOpts.encoding);
  const stderr = decodeOutput(res.stderr_hex, normOpts.encoding);
  let error = null;
  if (res.error) {
    error = new Error(res.error);
    if (res.error_code) {
      error.code = res.error_code;
    }
  }

  return {
    pid: res.pid || 0,
    output: [null, stdout, stderr],
    stdout,
    stderr,
    status: res.status,
    signal: res.signal || null,
    error,
  };
}

function runSyncOrThrow(command, args, opts) {
  const res = spawnSync(command, args, opts);
  if (res.error || res.status !== 0) {
    const err = res.error || new Error(`Command failed with status ${res.status}`);
    err.status = res.status;
    err.signal = res.signal;
    err.output = res.output;
    err.stdout = res.stdout;
    err.stderr = res.stderr;
    throw err;
  }
  return res.stdout;
}

function execSync(command, options) {
  const opts = Object.assign({}, options);
  if (opts.shell === undefined) {
    opts.shell = true;
  }
  return runSyncOrThrow(command, [], opts);
}

function execFileSync(file, args, options) {
  const [normArgs, normOpts] = normalizeSpawnArgs(args, options);
  const opts = Object.assign({}, normOpts);
  if (opts.shell === undefined) {
    opts.shell = false;
  }
  return runSyncOrThrow(file, normArgs, opts);
}

module.exports = {
  ChildProcess,
  spawn,
  exec,
  execFile,
  spawnSync,
  execSync,
  execFileSync,
};
