// Built-in node:fs implementation for KodKodJS

function isAbsolutePath(p) {
  if (p.length === 0) return false;
  const c0 = p.charCodeAt(0);
  if (c0 === 47 /* / */ || c0 === 92 /* \ */) return true;
  if (
    p.length >= 3 &&
    ((c0 >= 65 && c0 <= 90) || (c0 >= 97 && c0 <= 122)) &&
    p.charCodeAt(1) === 58 /* : */
  ) {
    const c2 = p.charCodeAt(2);
    return c2 === 47 || c2 === 92;
  }
  return false;
}

function resolvePath(p) {
  if (typeof p !== 'string') {
    throw new TypeError('The "path" argument must be of type string');
  }
  if (isAbsolutePath(p)) return p;
  const cwd = typeof process !== 'undefined' ? process.cwd() : '.';
  const sep = typeof process !== 'undefined' && process.platform === 'win32' ? '\\' : '/';
  return (cwd.endsWith('/') || cwd.endsWith('\\') ? cwd : cwd + sep) + p;
}

const fs = {
  readFileSync(path, options) {
    const fullPath = resolvePath(path);
    let encoding = typeof options === 'string' ? options : (options && options.encoding);
    const isBinary = !encoding || encoding === 'buffer';
    const raw = __kod_read_file_sync(fullPath, isBinary);
    if (raw === null || raw === undefined) {
      const err = new Error(`ENOENT: no such file or directory, open '${path}'`);
      err.code = 'ENOENT';
      err.path = path;
      throw err;
    }
    if (isBinary) {
      const { Buffer } = require('node:buffer');
      return Buffer.from(raw, 'hex');
    }
    return raw;
  },

  writeFileSync(path, data) {
    const fullPath = resolvePath(path);
    let isHex = false;
    let payload = data;
    if (typeof Buffer !== 'undefined' && Buffer.isBuffer(data)) {
      isHex = true;
      payload = data.toString('hex');
    } else if (data instanceof Uint8Array) {
      const { Buffer } = require('node:buffer');
      isHex = true;
      payload = Buffer.from(data).toString('hex');
    } else {
      payload = typeof data === 'string' ? data : String(data);
    }
    const ok = __kod_write_file_sync(fullPath, payload, isHex);
    if (!ok) {
      throw new Error(`Failed to write file '${path}'`);
    }
  },

  existsSync(path) {
    if (typeof path !== 'string') return false;
    const fullPath = resolvePath(path);
    return Boolean(__kod_file_exists(fullPath));
  },

  mkdirSync(path, options) {
    const fullPath = resolvePath(path);
    const recursive = Boolean(options && options.recursive);
    const ok = __kod_mkdir_sync(fullPath, recursive);
    if (!ok) {
      throw new Error(`Failed to create directory '${path}'`);
    }
  },

  rmSync(path, options) {
    const fullPath = resolvePath(path);
    const recursive = Boolean(options && options.recursive);
    const force = Boolean(options && options.force);
    const ok = __kod_rm_sync(fullPath, recursive, force);
    if (!ok) {
      throw new Error(`Failed to remove '${path}'`);
    }
  },

  statSync(path) {
    const fullPath = resolvePath(path);
    const raw = __kod_stat_sync(fullPath);
    if (!raw) {
      const err = new Error(`ENOENT: no such file or directory, stat '${path}'`);
      err.code = 'ENOENT';
      throw err;
    }
    const meta = JSON.parse(raw);
    return {
      isFile: () => Boolean(meta.isFile),
      isDirectory: () => Boolean(meta.isDirectory),
      size: Number(meta.size) || 0
    };
  },

  readFile(path, options, callback) {
    if (typeof options === 'function') {
      callback = options;
      options = 'utf8';
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    setTimeout(() => {
      try {
        const data = fs.readFileSync(path, options);
        callback(null, data);
      } catch (err) {
        callback(err);
      }
    }, 0);
  },

  writeFile(path, data, options, callback) {
    if (typeof options === 'function') {
      callback = options;
      options = {};
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    setTimeout(() => {
      try {
        fs.writeFileSync(path, data);
        callback(null);
      } catch (err) {
        callback(err);
      }
    }, 0);
  },

  createReadStream(path, options = {}) {
    const streamModule = require('node:stream');
    const fullPath = resolvePath(path);
    const readStream = new streamModule.Readable({
      encoding: options.encoding || null,
      highWaterMark: options.highWaterMark || 64 * 1024
    });

    readStream.path = fullPath;
    readStream.bytesRead = 0;

    setTimeout(() => {
      try {
        if (!fs.existsSync(fullPath)) {
          const err = new Error(`ENOENT: no such file or directory, open '${fullPath}'`);
          err.code = 'ENOENT';
          readStream.destroy(err);
          return;
        }
        const data = fs.readFileSync(fullPath, options.encoding);
        readStream.bytesRead = data.length;
        readStream.push(data);
        readStream.push(null);
      } catch (err) {
        readStream.destroy(err);
      }
    }, 0);

    return readStream;
  },

  createWriteStream(path, options = {}) {
    const streamModule = require('node:stream');
    const fullPath = resolvePath(path);
    const chunks = [];

    const writeStream = new streamModule.Writable({
      defaultEncoding: options.encoding || 'utf8',
      write(chunk, encoding, callback) {
        chunks.push(chunk);
        callback(null);
      },
      final(callback) {
        try {
          const { Buffer } = require('node:buffer');
          const totalBuffer = Buffer.concat(chunks.map(c => Buffer.isBuffer(c) ? c : Buffer.from(c)));
          fs.writeFileSync(fullPath, totalBuffer);
          callback(null);
        } catch (err) {
          callback(err);
        }
      }
    });

    writeStream.path = fullPath;
    writeStream.bytesWritten = 0;
    return writeStream;
  }
};

fs.promises = {
  readFile(path, options) {
    return new Promise((resolve, reject) => {
      fs.readFile(path, options, (err, data) => {
        if (err) reject(err);
        else resolve(data);
      });
    });
  },

  writeFile(path, data, options) {
    return new Promise((resolve, reject) => {
      fs.writeFile(path, data, options, (err) => {
        if (err) reject(err);
        else resolve();
      });
    });
  },

  mkdir(path, options) {
    return new Promise((resolve, reject) => {
      setTimeout(() => {
        try {
          fs.mkdirSync(path, options);
          resolve();
        } catch (err) {
          reject(err);
        }
      }, 0);
    });
  },

  rm(path, options) {
    return new Promise((resolve, reject) => {
      setTimeout(() => {
        try {
          fs.rmSync(path, options);
          resolve();
        } catch (err) {
          reject(err);
        }
      }, 0);
    });
  }
};

module.exports = fs;
module.exports.default = fs;
module.exports.promises = fs.promises;
