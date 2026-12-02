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

function makeFsError(code, message, path) {
  const err = new Error(message || `${code}: fs error`);
  err.code = code || 'EIO';
  if (path !== undefined) {
    err.path = path;
  }
  return err;
}

function toBufferZeroCopy(uint8) {
  const { Buffer } = require('node:buffer');
  return new Buffer(uint8.buffer, uint8.byteOffset, uint8.byteLength);
}

function makeStatsObject(raw) {
  const mtimeMs = Number(raw.mtimeMs) || 0;
  const ctimeMs = Number(raw.ctimeMs) || mtimeMs;
  const birthtimeMs = Number(raw.birthtimeMs) || mtimeMs;
  return {
    isFile: () => Boolean(raw.isFile),
    isDirectory: () => Boolean(raw.isDirectory),
    isSymbolicLink: () => Boolean(raw.isSymbolicLink),
    size: Number(raw.size) || 0,
    mtimeMs,
    ctimeMs,
    birthtimeMs,
    mtime: new Date(mtimeMs),
    ctime: new Date(ctimeMs),
    birthtime: new Date(birthtimeMs),
  };
}

function makeDirent(entry) {
  return {
    name: entry.name,
    isFile: () => Boolean(entry.isFile),
    isDirectory: () => Boolean(entry.isDirectory),
    isSymbolicLink: () => Boolean(entry.isSymbolicLink),
  };
}

function encodeDataPayload(data, encoding) {
  if (typeof Buffer !== 'undefined' && Buffer.isBuffer(data)) {
    return data;
  }
  if (ArrayBuffer.isView(data)) {
    return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  }
  const str = typeof data === 'string' ? data : String(data);
  if (encoding && encoding !== 'utf8' && encoding !== 'utf-8') {
    const { Buffer } = require('node:buffer');
    return Buffer.from(str, encoding);
  }
  return str;
}

function callFsSync(op, a1, a2, a3, pathForErr) {
  const res = JSON.parse(__kod_fs_sync(op, a1, a2, a3));
  if (!res.ok) {
    throw makeFsError(res.errCode, res.errMessage, pathForErr);
  }
  return res;
}

function dispatchFsAsync(op, a1, a2, a3, onDone) {
  if (!globalThis.__kod_fs_callbacks) {
    globalThis.__kod_fs_callbacks = new Map();
  }
  const id = __kod_fs_async(op, a1, a2, a3);
  globalThis.__kod_fs_callbacks.set(id, onDone);
}

function normalizeEncodingArg(options) {
  if (typeof options === 'string') return options;
  if (options && typeof options === 'object' && options.encoding) return options.encoding;
  return null;
}

const fs = {
  readFileSync(path, options) {
    const fullPath = resolvePath(path);
    const encoding = normalizeEncodingArg(options);
    if (encoding === 'utf8' || encoding === 'utf-8') {
      const rawText = __kod_read_file_sync(fullPath, false);
      if (rawText === null || rawText === undefined) {
        throw makeFsError('ENOENT', `ENOENT: no such file or directory, open '${path}'`, path);
      }
      return rawText;
    }
    const raw = __kod_read_file_sync(fullPath, true);
    if (raw === null || raw === undefined) {
      throw makeFsError('ENOENT', `ENOENT: no such file or directory, open '${path}'`, path);
    }
    const buf = toBufferZeroCopy(raw);
    if (encoding && encoding !== 'buffer') {
      return buf.toString(encoding);
    }
    return buf;
  },

  writeFileSync(path, data, options) {
    const fullPath = resolvePath(path);
    const encoding = normalizeEncodingArg(options);
    callFsSync('writeFile', fullPath, encodeDataPayload(data, encoding), undefined, path);
  },

  appendFileSync(path, data, options) {
    const fullPath = resolvePath(path);
    const encoding = normalizeEncodingArg(options);
    callFsSync('appendFile', fullPath, encodeDataPayload(data, encoding), undefined, path);
  },

  existsSync(path) {
    if (typeof path !== 'string') return false;
    return Boolean(__kod_file_exists(resolvePath(path)));
  },

  mkdirSync(path, options) {
    const fullPath = resolvePath(path);
    const recursive = Boolean(options && options.recursive);
    callFsSync('mkdir', fullPath, recursive, undefined, path);
  },

  rmSync(path, options) {
    const fullPath = resolvePath(path);
    const recursive = Boolean(options && options.recursive);
    const force = Boolean(options && options.force);
    callFsSync('rm', fullPath, recursive, force, path);
  },

  rmdirSync(path) {
    const fullPath = resolvePath(path);
    callFsSync('rmdir', fullPath, undefined, undefined, path);
  },

  unlinkSync(path) {
    const fullPath = resolvePath(path);
    callFsSync('unlink', fullPath, undefined, undefined, path);
  },

  renameSync(oldPath, newPath) {
    callFsSync('rename', resolvePath(oldPath), resolvePath(newPath), undefined, oldPath);
  },

  readdirSync(path, options) {
    const fullPath = resolvePath(path);
    const res = callFsSync('readdir', fullPath, undefined, undefined, path);
    const entries = res.entries || [];
    if (options && options.withFileTypes) {
      return entries.map(makeDirent);
    }
    return entries.map((e) => e.name);
  },

  statSync(path) {
    const fullPath = resolvePath(path);
    const res = callFsSync('stat', fullPath, undefined, undefined, path);
    return makeStatsObject(res.stat);
  },

  lstatSync(path) {
    const fullPath = resolvePath(path);
    const res = callFsSync('lstat', fullPath, undefined, undefined, path);
    return makeStatsObject(res.stat);
  },

  openSync(path, flags = 'r') {
    const fullPath = resolvePath(path);
    const res = callFsSync('open', fullPath, String(flags || 'r'), undefined, path);
    return res.fd;
  },

  closeSync(fd) {
    callFsSync('close', fd, undefined, undefined);
  },

  fstatSync(fd) {
    const res = callFsSync('fstat', fd, undefined, undefined);
    return makeStatsObject(res.stat);
  },

  readSync(fd, buffer, offset = 0, length = 0, position = null) {
    const len = Math.max(0, Number(length) || 0);
    const pos = position === undefined ? null : position;
    const raw = __kod_fs_read_fd_sync(fd, len, pos);
    if (typeof raw === 'string') {
      const err = JSON.parse(raw);
      throw makeFsError(err.errCode, err.errMessage);
    }
    const n = Math.min(raw.length, Math.max(0, buffer.length - offset));
    buffer.set(raw.subarray(0, n), offset);
    return n;
  },

  writeSync(fd, buffer, offsetOrPos, length, position) {
    if (typeof buffer === 'string') {
      const pos = typeof offsetOrPos === 'number' ? offsetOrPos : null;
      const enc = typeof length === 'string' ? length : 'utf8';
      const payload = encodeDataPayload(buffer, enc);
      const res = callFsSync('write_fd', fd, payload, pos);
      return res.bytesCount;
    }
    const off = Number(offsetOrPos) || 0;
    const len = length !== undefined && length !== null ? Number(length) : (buffer.length - off);
    const pos = position === undefined ? null : position;
    const slice = buffer.subarray(off, off + len);
    const res = callFsSync('write_fd', fd, slice, pos);
    return res.bytesCount;
  },

  readFile(path, options, callback) {
    if (typeof options === 'function') {
      callback = options;
      options = null;
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    const fullPath = resolvePath(path);
    const encoding = normalizeEncodingArg(options);
    const isUtf8 = encoding === 'utf8' || encoding === 'utf-8';
    dispatchFsAsync('readFile', fullPath, isUtf8, undefined, (ev) => {
      if (!ev.ok) {
        callback(makeFsError(ev.errCode, ev.errMessage, path));
        return;
      }
      if (isUtf8) {
        callback(null, ev.text || '');
        return;
      }
      const raw = __kod_fs_take_bytes(ev.id);
      const buf = raw ? toBufferZeroCopy(raw) : toBufferZeroCopy(new Uint8Array(0));
      if (encoding && encoding !== 'buffer') {
        callback(null, buf.toString(encoding));
      } else {
        callback(null, buf);
      }
    });
  },

  writeFile(path, data, options, callback) {
    if (typeof options === 'function') {
      callback = options;
      options = {};
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    const fullPath = resolvePath(path);
    const encoding = normalizeEncodingArg(options);
    dispatchFsAsync('writeFile', fullPath, encodeDataPayload(data, encoding), undefined, (ev) => {
      if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage, path));
      else callback(null);
    });
  },

  appendFile(path, data, options, callback) {
    if (typeof options === 'function') {
      callback = options;
      options = {};
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    const fullPath = resolvePath(path);
    const encoding = normalizeEncodingArg(options);
    dispatchFsAsync('appendFile', fullPath, encodeDataPayload(data, encoding), undefined, (ev) => {
      if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage, path));
      else callback(null);
    });
  },

  stat(path, options, callback) {
    if (typeof options === 'function') {
      callback = options;
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    dispatchFsAsync('stat', resolvePath(path), undefined, undefined, (ev) => {
      if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage, path));
      else callback(null, makeStatsObject(ev.stat));
    });
  },

  lstat(path, options, callback) {
    if (typeof options === 'function') {
      callback = options;
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    dispatchFsAsync('lstat', resolvePath(path), undefined, undefined, (ev) => {
      if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage, path));
      else callback(null, makeStatsObject(ev.stat));
    });
  },

  fstat(fd, options, callback) {
    if (typeof options === 'function') {
      callback = options;
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    dispatchFsAsync('fstat', fd, undefined, undefined, (ev) => {
      if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage));
      else callback(null, makeStatsObject(ev.stat));
    });
  },

  readdir(path, options, callback) {
    if (typeof options === 'function') {
      callback = options;
      options = {};
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    const withFileTypes = Boolean(options && options.withFileTypes);
    dispatchFsAsync('readdir', resolvePath(path), undefined, undefined, (ev) => {
      if (!ev.ok) {
        callback(makeFsError(ev.errCode, ev.errMessage, path));
        return;
      }
      const entries = ev.entries || [];
      callback(null, withFileTypes ? entries.map(makeDirent) : entries.map((e) => e.name));
    });
  },

  mkdir(path, options, callback) {
    if (typeof options === 'function') {
      callback = options;
      options = {};
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    const recursive = Boolean(options && options.recursive);
    dispatchFsAsync('mkdir', resolvePath(path), recursive, undefined, (ev) => {
      if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage, path));
      else callback(null);
    });
  },

  rm(path, options, callback) {
    if (typeof options === 'function') {
      callback = options;
      options = {};
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    const recursive = Boolean(options && options.recursive);
    const force = Boolean(options && options.force);
    dispatchFsAsync('rm', resolvePath(path), recursive, force, (ev) => {
      if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage, path));
      else callback(null);
    });
  },

  rmdir(path, options, callback) {
    if (typeof options === 'function') {
      callback = options;
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    dispatchFsAsync('rmdir', resolvePath(path), undefined, undefined, (ev) => {
      if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage, path));
      else callback(null);
    });
  },

  unlink(path, callback) {
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    dispatchFsAsync('unlink', resolvePath(path), undefined, undefined, (ev) => {
      if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage, path));
      else callback(null);
    });
  },

  rename(oldPath, newPath, callback) {
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    dispatchFsAsync('rename', resolvePath(oldPath), resolvePath(newPath), undefined, (ev) => {
      if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage, oldPath));
      else callback(null);
    });
  },

  open(path, flags, mode, callback) {
    if (typeof flags === 'function') {
      callback = flags;
      flags = 'r';
    } else if (typeof mode === 'function') {
      callback = mode;
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    dispatchFsAsync('open', resolvePath(path), String(flags || 'r'), undefined, (ev) => {
      if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage, path));
      else callback(null, ev.fd);
    });
  },

  close(fd, callback) {
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    dispatchFsAsync('close', fd, undefined, undefined, (ev) => {
      if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage));
      else callback(null);
    });
  },

  read(fd, buffer, offset = 0, length = 0, position = null, callback) {
    if (typeof offset === 'function') {
      callback = offset;
      offset = 0;
      length = buffer.length;
      position = null;
    } else if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    const len = Math.max(0, Number(length) || 0);
    const pos = position === undefined ? null : position;
    dispatchFsAsync('read_fd', fd, len, pos, (ev) => {
      if (!ev.ok) {
        callback(makeFsError(ev.errCode, ev.errMessage));
        return;
      }
      const raw = __kod_fs_take_bytes(ev.id);
      if (!raw || raw.length === 0) {
        callback(null, 0, buffer);
        return;
      }
      const n = Math.min(raw.length, Math.max(0, buffer.length - offset));
      buffer.set(raw.subarray(0, n), offset);
      callback(null, n, buffer);
    });
  },

  write(fd, buffer, offsetOrPos, length, position, callback) {
    let cb = callback;
    let payload;
    let pos = null;
    if (typeof buffer === 'string') {
      let encoding = 'utf8';
      if (typeof offsetOrPos === 'function') {
        cb = offsetOrPos;
      } else if (typeof length === 'function') {
        cb = length;
        if (typeof offsetOrPos === 'number') pos = offsetOrPos;
      } else if (typeof position === 'function') {
        cb = position;
        pos = typeof offsetOrPos === 'number' ? offsetOrPos : null;
        if (typeof length === 'string') encoding = length;
      }
      payload = encodeDataPayload(buffer, encoding);
    } else {
      let off = 0;
      let len = buffer.length;
      if (typeof offsetOrPos === 'function') {
        cb = offsetOrPos;
      } else if (typeof length === 'function') {
        cb = length;
        off = Number(offsetOrPos) || 0;
        len = buffer.length - off;
      } else if (typeof position === 'function') {
        cb = position;
        off = Number(offsetOrPos) || 0;
        len = length !== undefined && length !== null ? Number(length) : (buffer.length - off);
      } else {
        off = Number(offsetOrPos) || 0;
        len = length !== undefined && length !== null ? Number(length) : (buffer.length - off);
        pos = position === undefined ? null : position;
      }
      payload = buffer.subarray(off, off + len);
    }
    if (typeof cb !== 'function') {
      throw new TypeError('Callback must be a function');
    }
    dispatchFsAsync('write_fd', fd, payload, pos, (ev) => {
      if (!ev.ok) cb(makeFsError(ev.errCode, ev.errMessage));
      else cb(null, ev.bytesCount || 0, buffer);
    });
  },

  createReadStream(path, options = {}) {
    const streamModule = require('node:stream');
    const fullPath = resolvePath(path);
    const highWaterMark = options.highWaterMark || 64 * 1024;
    const autoClose = options.autoClose !== false;
    const startPos = options.start !== undefined ? Number(options.start) : 0;
    const endPos = options.end !== undefined ? Number(options.end) : Infinity;

    const readStream = new streamModule.Readable({
      encoding: options.encoding || null,
      highWaterMark,
    });

    readStream.path = fullPath;
    readStream.bytesRead = 0;

    let fd = null;
    let currentPos = startPos;
    let inFlight = false;
    let finished = false;
    let fdClosed = false;

    function closeFdOnce() {
      if (fd !== null && !fdClosed && autoClose) {
        fdClosed = true;
        const closingFd = fd;
        fd = null;
        dispatchFsAsync('close', closingFd, undefined, undefined, () => {});
      }
    }

    function pumpChunk() {
      if (finished || readStream._destroyed || inFlight || fd === null || readStream.isPaused()) {
        return;
      }
      if (currentPos > endPos) {
        finished = true;
        closeFdOnce();
        readStream.push(null);
        return;
      }
      const remaining = endPos === Infinity ? highWaterMark : Math.min(highWaterMark, endPos - currentPos + 1);
      if (remaining <= 0) {
        finished = true;
        closeFdOnce();
        readStream.push(null);
        return;
      }
      inFlight = true;
      dispatchFsAsync('read_fd', fd, remaining, currentPos, (ev) => {
        inFlight = false;
        if (finished || readStream._destroyed) {
          closeFdOnce();
          return;
        }
        if (!ev.ok) {
          finished = true;
          closeFdOnce();
          readStream.destroy(makeFsError(ev.errCode, ev.errMessage, fullPath));
          return;
        }
        const raw = __kod_fs_take_bytes(ev.id);
        if (!raw || raw.length === 0) {
          finished = true;
          closeFdOnce();
          readStream.push(null);
          return;
        }
        readStream.bytesRead += raw.length;
        currentPos += raw.length;
        const keepReading = readStream.push(toBufferZeroCopy(raw));
        if (currentPos > endPos) {
          finished = true;
          closeFdOnce();
          readStream.push(null);
          return;
        }
        if (keepReading && !readStream.isPaused()) {
          pumpChunk();
        }
      });
    }

    const origDestroy = readStream.destroy.bind(readStream);
    readStream.destroy = function (err) {
      finished = true;
      closeFdOnce();
      return origDestroy(err);
    };

    readStream._read = () => {
      pumpChunk();
    };
    readStream.on('resume', () => {
      pumpChunk();
    });

    dispatchFsAsync('open', fullPath, options.flags || 'r', undefined, (ev) => {
      if (!ev.ok) {
        finished = true;
        readStream.destroy(makeFsError(ev.errCode, ev.errMessage, fullPath));
        return;
      }
      if (readStream._destroyed) {
        dispatchFsAsync('close', ev.fd, undefined, undefined, () => {});
        return;
      }
      fd = ev.fd;
      readStream.emit('open', fd);
      if (readStream.readableFlowing !== false) {
        pumpChunk();
      }
    });

    return readStream;
  },

  createWriteStream(path, options = {}) {
    const streamModule = require('node:stream');
    const fullPath = resolvePath(path);
    const autoClose = options.autoClose !== false;
    const defaultEncoding = options.encoding || 'utf8';

    let fd = null;
    let opening = true;
    let openErr = null;
    let position = options.start !== undefined ? Number(options.start) : null;
    const openWaiters = [];

    function withOpenFd(fn) {
      if (!opening) {
        fn(openErr, fd);
      } else {
        openWaiters.push(fn);
      }
    }

    const writeStream = new streamModule.Writable({
      defaultEncoding,
      highWaterMark: options.highWaterMark || 16384,
      write(chunk, encoding, callback) {
        const payload = encodeDataPayload(chunk, encoding || defaultEncoding);
        withOpenFd((err, openFd) => {
          if (err) {
            callback(err);
            return;
          }
          dispatchFsAsync('write_fd', openFd, payload, position, (ev) => {
            if (!ev.ok) {
              callback(makeFsError(ev.errCode, ev.errMessage, fullPath));
              return;
            }
            const written = ev.bytesCount || 0;
            writeStream.bytesWritten += written;
            if (position !== null) {
              position += written;
            }
            callback(null);
          });
        });
      },
      final(callback) {
        withOpenFd((err, openFd) => {
          if (err || openFd === null || !autoClose) {
            if (!err) writeStream.emit('close');
            callback(err || null);
            return;
          }
          fd = null;
          dispatchFsAsync('close', openFd, undefined, undefined, (ev) => {
            writeStream.emit('close');
            if (!ev.ok) callback(makeFsError(ev.errCode, ev.errMessage, fullPath));
            else callback(null);
          });
        });
      }
    });

    writeStream.path = fullPath;
    writeStream.bytesWritten = 0;

    dispatchFsAsync('open', fullPath, options.flags || 'w', undefined, (ev) => {
      opening = false;
      if (!ev.ok) {
        openErr = makeFsError(ev.errCode, ev.errMessage, fullPath);
      } else {
        fd = ev.fd;
        writeStream.emit('open', fd);
      }
      while (openWaiters.length > 0) {
        const waiter = openWaiters.shift();
        waiter(openErr, fd);
      }
      if (openErr) {
        writeStream.destroy(openErr);
      }
    });

    return writeStream;
  }
};

function promisifyCall(fn) {
  return (...args) =>
    new Promise((resolve, reject) => {
      fn(...args, (err, res) => {
        if (err) reject(err);
        else resolve(res);
      });
    });
}

fs.promises = {
  readFile: promisifyCall(fs.readFile),
  writeFile: promisifyCall(fs.writeFile),
  appendFile: promisifyCall(fs.appendFile),
  stat: promisifyCall(fs.stat),
  lstat: promisifyCall(fs.lstat),
  readdir: promisifyCall(fs.readdir),
  mkdir: promisifyCall(fs.mkdir),
  rm: promisifyCall(fs.rm),
  rmdir: promisifyCall(fs.rmdir),
  unlink: promisifyCall(fs.unlink),
  rename: promisifyCall(fs.rename),
  open(path, flags = 'r', mode) {
    return new Promise((resolve, reject) => {
      fs.open(path, flags, mode, (err, fd) => {
        if (err) {
          reject(err);
          return;
        }
        resolve({
          fd,
          read(buffer, offset = 0, length = buffer.length, position = null) {
            return new Promise((resRead, rejRead) => {
              fs.read(fd, buffer, offset, length, position, (e, bytesRead, buf) => {
                if (e) rejRead(e);
                else resRead({ bytesRead, buffer: buf });
              });
            });
          },
          write(buffer, offset, length, position) {
            return new Promise((resWrite, rejWrite) => {
              fs.write(fd, buffer, offset, length, position, (e, bytesWritten, buf) => {
                if (e) rejWrite(e);
                else resWrite({ bytesWritten, buffer: buf });
              });
            });
          },
          stat() {
            return promisifyCall(fs.fstat)(fd);
          },
          close() {
            return promisifyCall(fs.close)(fd);
          }
        });
      });
    });
  }
};

module.exports = fs;
module.exports.default = fs;
module.exports.promises = fs.promises;
