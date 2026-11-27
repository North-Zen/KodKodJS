// Built-in node:path implementation for KodKodJS
const isWindows = typeof process !== 'undefined' && process.platform === 'win32';
const sep = isWindows ? '\\' : '/';
const delimiter = isWindows ? ';' : ':';

function normalizeStringPosix(path, allowAboveRoot) {
  let res = '';
  let lastSegmentLength = 0;
  let lastSlash = -1;
  let dots = 0;
  let code = 0;

  for (let i = 0; i <= path.length; ++i) {
    if (i < path.length) {
      code = path.charCodeAt(i);
    } else if (code === 47 /* / */) {
      break;
    } else {
      code = 47 /* / */;
    }

    if (code === 47 /* / */) {
      if (lastSlash === i - 1 || dots === 1) {
        // NOOP
      } else if (dots === 2) {
        if (res.length < 2 || lastSegmentLength !== 2 ||
            res.charCodeAt(res.length - 1) !== 46 ||
            res.charCodeAt(res.length - 2) !== 46) {
          if (res.length > 2) {
            const lastSlashIndex = res.lastIndexOf('/');
            if (lastSlashIndex === -1) {
              res = '';
              lastSegmentLength = 0;
            } else {
              res = res.slice(0, lastSlashIndex);
              lastSegmentLength = res.length - 1 - res.lastIndexOf('/');
            }
            lastSlash = i;
            dots = 0;
            continue;
          } else if (res.length !== 0) {
            res = '';
            lastSegmentLength = 0;
            lastSlash = i;
            dots = 0;
            continue;
          }
        }
        if (allowAboveRoot) {
          res += res.length > 0 ? '/..' : '..';
          lastSegmentLength = 2;
        }
      } else {
        if (res.length > 0)
          res += `/${path.slice(lastSlash + 1, i)}`;
        else
          res = path.slice(lastSlash + 1, i);
        lastSegmentLength = i - lastSlash - 1;
      }
      lastSlash = i;
      dots = 0;
    } else if (code === 46 /* . */ && dots !== -1) {
      ++dots;
    } else {
      dots = -1;
    }
  }
  return res;
}

const posix = {
  sep: '/',
  delimiter: ':',

  resolve(...args) {
    let resolvedPath = '';
    let resolvedAbsolute = false;

    for (let i = args.length - 1; i >= -1 && !resolvedAbsolute; i--) {
      const path = i >= 0 ? args[i] : (typeof process !== 'undefined' ? process.cwd() : '/');
      if (typeof path !== 'string' || path.length === 0) continue;

      resolvedPath = `${path}/${resolvedPath}`;
      resolvedAbsolute = path.charCodeAt(0) === 47 /* / */;
    }

    resolvedPath = normalizeStringPosix(resolvedPath, !resolvedAbsolute);

    if (resolvedAbsolute) {
      return `/${resolvedPath}`;
    }
    return resolvedPath.length > 0 ? resolvedPath : '.';
  },

  normalize(path) {
    if (typeof path !== 'string') return '.';
    if (path.length === 0) return '.';
    const isAbs = path.charCodeAt(0) === 47;
    const trailingSeparator = path.charCodeAt(path.length - 1) === 47;

    let res = normalizeStringPosix(path, !isAbs);
    if (res.length === 0) {
      if (isAbs) return '/';
      return trailingSeparator ? './' : '.';
    }
    if (trailingSeparator) res += '/';
    return isAbs ? `/${res}` : res;
  },

  isAbsolute(path) {
    return typeof path === 'string' && path.length > 0 && path.charCodeAt(0) === 47;
  },

  join(...args) {
    if (args.length === 0) return '.';
    let joined;
    for (let i = 0; i < args.length; ++i) {
      const arg = args[i];
      if (typeof arg !== 'string') continue;
      if (arg.length > 0) {
        if (joined === undefined) joined = arg;
        else joined += `/${arg}`;
      }
    }
    if (joined === undefined) return '.';
    return posix.normalize(joined);
  },

  dirname(path) {
    if (typeof path !== 'string' || path.length === 0) return '.';
    const hasRoot = path.charCodeAt(0) === 47;
    let end = -1;
    let matchedSlash = true;
    for (let i = path.length - 1; i >= 1; --i) {
      if (path.charCodeAt(i) === 47) {
        if (!matchedSlash) {
          end = i;
          break;
        }
      } else {
        matchedSlash = false;
      }
    }

    if (end === -1) return hasRoot ? '/' : '.';
    if (hasRoot && end === 1) return '//';
    return path.slice(0, end);
  },

  basename(path, ext) {
    if (typeof path !== 'string') return '';
    let start = 0;
    let end = -1;
    let matchedSlash = true;

    for (let i = path.length - 1; i >= 0; --i) {
      if (path.charCodeAt(i) === 47) {
        if (!matchedSlash) {
          start = i + 1;
          break;
        }
      } else if (end === -1) {
        matchedSlash = false;
        end = i + 1;
      }
    }

    if (end === -1) return '';
    let base = path.slice(start, end);
    if (ext && typeof ext === 'string' && ext.length > 0 && base.endsWith(ext) && ext.length < base.length) {
      base = base.slice(0, base.length - ext.length);
    }
    return base;
  },

  extname(path) {
    if (typeof path !== 'string') return '';
    let startDot = -1;
    let startPart = 0;
    let end = -1;
    let matchedSlash = true;
    let preDotState = 0;

    for (let i = path.length - 1; i >= 0; --i) {
      const code = path.charCodeAt(i);
      if (code === 47 /* / */) {
        if (!matchedSlash) {
          startPart = i + 1;
          break;
        }
        continue;
      }
      if (end === -1) {
        matchedSlash = false;
        end = i + 1;
      }
      if (code === 46 /* . */) {
        if (startDot === -1) startDot = i;
        else if (preDotState !== 1) preDotState = 1;
      } else if (startDot !== -1) {
        preDotState = -1;
      }
    }

    if (startDot === -1 || end === -1 || preDotState === 0 ||
        (preDotState === 1 && startDot === end - 1 && startDot === startPart + 1)) {
      return '';
    }
    return path.slice(startDot, end);
  },

  relative(from, to) {
    if (from === to) return '';
    from = posix.resolve(from);
    to = posix.resolve(to);
    if (from === to) return '';

    const fromParts = from.split('/').filter(Boolean);
    const toParts = to.split('/').filter(Boolean);
    const length = Math.min(fromParts.length, toParts.length);
    let samePartsLength = length;
    for (let i = 0; i < length; i++) {
      if (fromParts[i] !== toParts[i]) {
        samePartsLength = i;
        break;
      }
    }
    const outputParts = [];
    for (let i = samePartsLength; i < fromParts.length; i++) {
      outputParts.push('..');
    }
    for (let i = samePartsLength; i < toParts.length; i++) {
      outputParts.push(toParts[i]);
    }
    return outputParts.join('/');
  },

  parse(path) {
    if (typeof path !== 'string') {
      throw new TypeError('Path must be a string');
    }
    const isAbs = path.length > 0 && path.charCodeAt(0) === 47;
    const root = isAbs ? '/' : '';
    const dir = posix.dirname(path);
    const base = posix.basename(path);
    const ext = posix.extname(path);
    const name = ext.length > 0 ? base.slice(0, base.length - ext.length) : base;
    return {
      root,
      dir: dir === '.' && !path.startsWith('.') ? '' : dir,
      base,
      ext,
      name,
    };
  },

  format(pathObject) {
    if (pathObject === null || typeof pathObject !== 'object') {
      throw new TypeError('The "pathObject" argument must be of type Object');
    }
    const dir = pathObject.dir || pathObject.root || '';
    const base = pathObject.base || `${pathObject.name || ''}${pathObject.ext || ''}`;
    if (!dir) return base;
    return dir === pathObject.root ? `${dir}${base}` : `${dir}/${base}`;
  }
};

module.exports = posix;
module.exports.posix = posix;
module.exports.win32 = posix; // Fallback to posix for now
