// Built-in node:cluster implementation for KodKodJS
const EventEmitter = require('events');
const { spawn } = require('child_process');

const SCHED_NONE = 1;
const SCHED_RR = 2;

const env = (typeof process !== 'undefined' && process.env) ? process.env : {};
const isChild = env.KOD_WORKER_CHILD === '1';

class Worker extends EventEmitter {
  constructor(options = {}) {
    super();
    this.id = options.id || 1;
    this.process = options.process || null;
    this.exitedAfterDisconnect = false;
    this._connected = true;
    this._dead = false;
  }

  isConnected() {
    return this._connected;
  }

  isDead() {
    return this._dead;
  }

  send(message, sendHandle, options, callback) {
    if (typeof sendHandle === 'function') {
      callback = sendHandle;
    } else if (typeof options === 'function') {
      callback = options;
    }
    if (this.process && typeof this.process.send === 'function') {
      return this.process.send(message, sendHandle, options, callback);
    }
    if (typeof callback === 'function') {
      setTimeout(() => callback(null), 0);
    }
    return true;
  }

  kill(signal = 'SIGTERM') {
    this.exitedAfterDisconnect = true;
    if (this.process && typeof this.process.kill === 'function') {
      this.process.kill(signal);
    }
  }

  destroy(signal = 'SIGTERM') {
    this.kill(signal);
  }

  disconnect() {
    this.exitedAfterDisconnect = true;
    this._connected = false;
    this.emit('disconnect');
    this.kill('SIGTERM');
    return this;
  }
}

class Cluster extends EventEmitter {
  constructor() {
    super();
    this.Worker = Worker;
    this.SCHED_NONE = SCHED_NONE;
    this.SCHED_RR = SCHED_RR;
    this.schedulingPolicy = SCHED_RR;
    this.isWorker = isChild;
    this.isPrimary = !isChild;
    this.isMaster = !isChild;
    this.workers = {};
    this._nextWorkerId = 1;

    const argv = (typeof process !== 'undefined' && Array.isArray(process.argv)) ? process.argv : [];
    this.settings = {
      execArgv: [],
      exec: argv[1] || '',
      args: argv.slice(2),
      silent: false,
      stdio: ['inherit', 'inherit', 'inherit', 'ipc'],
    };

    if (isChild) {
      const id = Number(env.KOD_WORKER_ID || 1);
      this.worker = new Worker({
        id,
        process: typeof process !== 'undefined' ? process : null,
      });
    } else {
      this.worker = undefined;
    }
  }

  setupPrimary(options = {}) {
    if (options && typeof options === 'object') {
      if (options.exec && !options.args) {
        this.settings.args = [];
      }
      Object.assign(this.settings, options);
    }
    this.emit('setup', this.settings);
  }

  setupMaster(options = {}) {
    this.setupPrimary(options);
  }

  fork(extraEnv = {}) {
    if (!this.isPrimary) {
      throw new Error('cluster.fork() can only be called from the primary process');
    }

    const id = this._nextWorkerId++;
    const execBin = (typeof process !== 'undefined' && (process.execPath || (Array.isArray(process.argv) && process.argv[0]))) || 'kod';
    const script = this.settings.exec || ((typeof process !== 'undefined' && process.argv && process.argv[1]) || '');
    const args = [];
    if (Array.isArray(this.settings.execArgv)) {
      args.push(...this.settings.execArgv);
    }
    if (script) {
      args.push(script);
    }
    if (Array.isArray(this.settings.args)) {
      args.push(...this.settings.args);
    }

    const childEnv = Object.assign({}, env, extraEnv || {}, {
      KOD_WORKER_CHILD: '1',
      KOD_WORKER_ID: String(id),
    });

    const child = spawn(execBin, args, {
      env: childEnv,
      stdio: this.settings.silent ? 'pipe' : 'inherit',
    });

    const worker = new Worker({ id, process: child });
    this.workers[id] = worker;

    this.emit('fork', worker);

    setTimeout(() => {
      if (!worker._dead) {
        worker.emit('online');
        this.emit('online', worker);
      }
    }, 0);

    child.on('exit', (code, signal) => {
      worker._dead = true;
      worker._connected = false;
      delete this.workers[id];
      worker.emit('exit', code, signal);
      this.emit('exit', worker, code, signal);
    });

    child.on('error', (err) => {
      worker.emit('error', err);
    });

    return worker;
  }

  disconnect(callback) {
    const list = Object.values(this.workers);
    let remaining = list.length;
    if (remaining === 0) {
      if (typeof callback === 'function') setTimeout(callback, 0);
      return;
    }
    for (const w of list) {
      w.once('exit', () => {
        remaining--;
        if (remaining === 0 && typeof callback === 'function') {
          callback();
        }
      });
      w.disconnect();
    }
  }
}

const cluster = new Cluster();
module.exports = cluster;
