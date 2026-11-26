// Built-in node:fs implementation for KodKodJS

function resolvePath(p) {
  if (typeof p !== 'string') {
    throw new TypeError('The "path" argument must be of type string');
  }
  if (p.startsWith('/')) return p;
  const cwd = typeof process !== 'undefined' ? process.cwd() : '.';
  return (cwd.endsWith('/') ? cwd : cwd + '/') + p;
}

const fs = {
  readFileSync(path, encoding = 'utf8') {
    const fullPath = resolvePath(path);
    const content = __kod_read_file_sync(fullPath);
    if (content === null || content === undefined) {
      const err = new Error(`ENOENT: no such file or directory, open '${path}'`);
      err.code = 'ENOENT';
      err.path = path;
      throw err;
    }
    return content;
  },

  writeFileSync(path, data) {
    const fullPath = resolvePath(path);
    const str = typeof data === 'string' ? data : String(data);
    const ok = __kod_write_file_sync(fullPath, str);
    if (!ok) {
      throw new Error(`Failed to write file '${path}'`);
    }
  },

  existsSync(path) {
    if (typeof path !== 'string') return false;
    const fullPath = resolvePath(path);
    return Boolean(__kod_file_exists(fullPath));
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
  }
};

module.exports = fs;
module.exports.default = fs;
module.exports.promises = fs.promises;
