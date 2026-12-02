// Built-in node:path implementation for KodKodJS
const isWindows = typeof process !== 'undefined' && process.platform === 'win32';

function isPosixSep(code) {
  return code === 47 /* / */;
}

function isWinSep(code) {
  return code === 47 /* / */ || code === 92 /* \ */;
}

function isWindowsDeviceRoot(code) {
  return (code >= 65 && code <= 90) || (code >= 97 && code <= 122);
}

function normalizeString(path, allowAboveRoot, separator, isPathSeparator) {
  let res = '';
  let lastSegmentLength = 0;
  let lastSlash = -1;
  let dots = 0;
  let code = 0;

  for (let i = 0; i <= path.length; ++i) {
    if (i < path.length) {
      code = path.charCodeAt(i);
    } else if (isPathSeparator(code)) {
      break;
    } else {
      code = 47 /* / */;
    }

    if (isPathSeparator(code)) {
      if (lastSlash === i - 1 || dots === 1) {
        // NOOP
      } else if (dots === 2) {
        if (
          res.length < 2 ||
          lastSegmentLength !== 2 ||
          res.charCodeAt(res.length - 1) !== 46 ||
          res.charCodeAt(res.length - 2) !== 46
        ) {
          if (res.length > 2) {
            const lastSlashIndex = res.lastIndexOf(separator);
            if (lastSlashIndex === -1) {
              res = '';
              lastSegmentLength = 0;
            } else {
              res = res.slice(0, lastSlashIndex);
              lastSegmentLength = res.length - 1 - res.lastIndexOf(separator);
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
          res += res.length > 0 ? `${separator}..` : '..';
          lastSegmentLength = 2;
        }
      } else {
        if (res.length > 0) {
          res += `${separator}${path.slice(lastSlash + 1, i)}`;
        } else {
          res = path.slice(lastSlash + 1, i);
        }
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

function validateString(value, name) {
  if (typeof value !== 'string') {
    throw new TypeError(`The "${name}" argument must be of type string. Received ${typeof value}`);
  }
}

const posix = {
  sep: '/',
  delimiter: ':',

  resolve(...args) {
    let resolvedPath = '';
    let resolvedAbsolute = false;

    for (let i = args.length - 1; i >= -1 && !resolvedAbsolute; i--) {
      const path = i >= 0 ? args[i] : (typeof process !== 'undefined' ? process.cwd() : '/');
      validateString(path, 'path');
      if (path.length === 0) continue;

      resolvedPath = `${path}/${resolvedPath}`;
      resolvedAbsolute = path.charCodeAt(0) === 47 /* / */;
    }

    resolvedPath = normalizeString(resolvedPath, !resolvedAbsolute, '/', isPosixSep);

    if (resolvedAbsolute) {
      return `/${resolvedPath}`;
    }
    return resolvedPath.length > 0 ? resolvedPath : '.';
  },

  normalize(path) {
    validateString(path, 'path');
    if (path.length === 0) return '.';
    const isAbs = path.charCodeAt(0) === 47;
    const trailingSeparator = path.charCodeAt(path.length - 1) === 47;

    let res = normalizeString(path, !isAbs, '/', isPosixSep);
    if (res.length === 0) {
      if (isAbs) return '/';
      return trailingSeparator ? './' : '.';
    }
    if (trailingSeparator) res += '/';
    return isAbs ? `/${res}` : res;
  },

  isAbsolute(path) {
    validateString(path, 'path');
    return path.length > 0 && path.charCodeAt(0) === 47;
  },

  join(...args) {
    if (args.length === 0) return '.';
    let joined;
    for (let i = 0; i < args.length; ++i) {
      const arg = args[i];
      validateString(arg, 'path');
      if (arg.length > 0) {
        if (joined === undefined) joined = arg;
        else joined += `/${arg}`;
      }
    }
    if (joined === undefined) return '.';
    return posix.normalize(joined);
  },

  dirname(path) {
    validateString(path, 'path');
    if (path.length === 0) return '.';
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

  basename(path, suffix) {
    if (suffix !== undefined) validateString(suffix, 'ext');
    validateString(path, 'path');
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
    if (suffix && suffix.length > 0 && base.endsWith(suffix) && suffix.length < base.length) {
      base = base.slice(0, base.length - suffix.length);
    }
    return base;
  },

  extname(path) {
    validateString(path, 'path');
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

    if (
      startDot === -1 ||
      end === -1 ||
      preDotState === 0 ||
      (preDotState === 1 && startDot === end - 1 && startDot === startPart + 1)
    ) {
      return '';
    }
    return path.slice(startDot, end);
  },

  relative(from, to) {
    validateString(from, 'from');
    validateString(to, 'to');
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
    validateString(path, 'path');
    if (path.length === 0) {
      return { root: '', dir: '', base: '', ext: '', name: '' };
    }
    const isAbs = path.charCodeAt(0) === 47;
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
  },

  toNamespacedPath(path) {
    return path;
  }
};

function win32RootEnd(path) {
  const len = path.length;
  if (len === 0) return { rootEnd: 0, device: '' };

  const code = path.charCodeAt(0);
  if (len === 1) {
    return isWinSep(code) ? { rootEnd: 1, device: '' } : { rootEnd: 0, device: '' };
  }

  if (isWinSep(code)) {
    if (isWinSep(path.charCodeAt(1))) {
      let j = 2;
      let last = j;
      while (j < len && !isWinSep(path.charCodeAt(j))) {
        j++;
      }
      if (j < len && j !== last) {
        last = j;
        while (j < len && isWinSep(path.charCodeAt(j))) {
          j++;
        }
        if (j < len && j !== last) {
          last = j;
          while (j < len && !isWinSep(path.charCodeAt(j))) {
            j++;
          }
          if (j === len) {
            return { rootEnd: len, device: path };
          }
          if (j !== last) {
            return { rootEnd: j + 1, device: path.slice(0, j + 1) };
          }
        }
      }
    }
    return { rootEnd: 1, device: '' };
  }

  if (isWindowsDeviceRoot(code) && path.charCodeAt(1) === 58 /* : */) {
    const devEnd = len > 2 && isWinSep(path.charCodeAt(2)) ? 3 : 2;
    return { rootEnd: devEnd, device: path.slice(0, 2) };
  }

  return { rootEnd: 0, device: '' };
}

const win32 = {
  sep: '\\',
  delimiter: ';',

  resolve(...args) {
    let resolvedDevice = '';
    let resolvedTail = '';
    let resolvedAbsolute = false;

    for (let i = args.length - 1; i >= -1; i--) {
      let path;
      if (i >= 0) {
        path = args[i];
      } else if (!resolvedDevice) {
        path = typeof process !== 'undefined' ? process.cwd() : '\\';
      } else {
        path =
          (typeof process !== 'undefined' && process.env && process.env[`=${resolvedDevice}`]) ||
          (typeof process !== 'undefined' ? process.cwd() : '\\');
        if (
          path === undefined ||
          (path.slice(0, 2).toLowerCase() !== resolvedDevice.toLowerCase() &&
            path.charCodeAt(2) === 92)
        ) {
          path = `${resolvedDevice}\\`;
        }
      }

      validateString(path, 'path');
      const len = path.length;
      if (len === 0) continue;

      let rootEnd = 0;
      let code = path.charCodeAt(0);
      let isAbs = false;

      if (len === 1) {
        if (isWinSep(code)) {
          rootEnd = 1;
          isAbs = true;
        }
      } else if (isWinSep(code)) {
        isAbs = true;
        if (isWinSep(path.charCodeAt(1))) {
          let j = 2;
          let last = j;
          while (j < len && !isWinSep(path.charCodeAt(j))) j++;
          if (j < len && j !== last) {
            const firstPart = path.slice(last, j);
            last = j;
            while (j < len && isWinSep(path.charCodeAt(j))) j++;
            if (j < len && j !== last) {
              last = j;
              while (j < len && !isWinSep(path.charCodeAt(j))) j++;
              if (j === len || j !== last) {
                resolvedDevice = `\\\\${firstPart}\\${path.slice(last, j)}`;
                rootEnd = j;
              }
            }
          }
        } else {
          rootEnd = 1;
        }
      } else if (isWindowsDeviceRoot(code) && path.charCodeAt(1) === 58 /* : */) {
        const device = path.slice(0, 2);
        rootEnd = 2;
        if (len > 2 && isWinSep(path.charCodeAt(2))) {
          isAbs = true;
          rootEnd = 3;
        }
        if (resolvedDevice.length === 0) {
          resolvedDevice = device;
        } else if (device.toLowerCase() !== resolvedDevice.toLowerCase()) {
          continue;
        }
      }

      if (!resolvedAbsolute) {
        const tail = path.slice(rootEnd);
        resolvedTail = `${tail}\\${resolvedTail}`;
        resolvedAbsolute = isAbs;
      }
      if (resolvedAbsolute && resolvedDevice.length > 0) {
        break;
      }
    }

    resolvedTail = normalizeString(resolvedTail, !resolvedAbsolute, '\\', isWinSep);

    return resolvedAbsolute
      ? `${resolvedDevice}\\${resolvedTail}`
      : `${resolvedDevice}${resolvedTail}` || '.';
  },

  normalize(path) {
    validateString(path, 'path');
    const len = path.length;
    if (len === 0) return '.';

    let rootEnd = 0;
    let device;
    let isAbsolute = false;
    const code = path.charCodeAt(0);

    if (len === 1) {
      return isPosixSep(code) ? '\\' : path;
    }
    if (isWinSep(code)) {
      isAbsolute = true;
      if (isWinSep(path.charCodeAt(1))) {
        let j = 2;
        let last = j;
        while (j < len && !isWinSep(path.charCodeAt(j))) j++;
        if (j < len && j !== last) {
          const firstPart = path.slice(last, j);
          last = j;
          while (j < len && isWinSep(path.charCodeAt(j))) j++;
          if (j < len && j !== last) {
            last = j;
            while (j < len && !isWinSep(path.charCodeAt(j))) j++;
            if (j === len) {
              return `\\\\${firstPart}\\${path.slice(last)}\\`;
            }
            if (j !== last) {
              device = `\\\\${firstPart}\\${path.slice(last, j)}`;
              rootEnd = j;
            }
          }
        }
      } else {
        rootEnd = 1;
      }
    } else if (isWindowsDeviceRoot(code) && path.charCodeAt(1) === 58 /* : */) {
      device = path.slice(0, 2);
      rootEnd = 2;
      if (len > 2 && isWinSep(path.charCodeAt(2))) {
        isAbsolute = true;
        rootEnd = 3;
      }
    }

    let tail = rootEnd < len ? normalizeString(path.slice(rootEnd), !isAbsolute, '\\', isWinSep) : '';
    if (tail.length === 0 && !isAbsolute) tail = '.';
    if (tail.length > 0 && isWinSep(path.charCodeAt(len - 1))) tail += '\\';
    if (device === undefined) {
      return isAbsolute ? `\\${tail}` : tail;
    }
    return isAbsolute ? `${device}\\${tail}` : `${device}${tail}`;
  },

  isAbsolute(path) {
    validateString(path, 'path');
    const len = path.length;
    if (len === 0) return false;
    const code = path.charCodeAt(0);
    return (
      isWinSep(code) ||
      (len > 2 && isWindowsDeviceRoot(code) && path.charCodeAt(1) === 58 && isWinSep(path.charCodeAt(2)))
    );
  },

  join(...args) {
    if (args.length === 0) return '.';
    let joined;
    let firstPart;
    for (let i = 0; i < args.length; ++i) {
      const arg = args[i];
      validateString(arg, 'path');
      if (arg.length > 0) {
        if (joined === undefined) {
          joined = firstPart = arg;
        } else {
          joined += `\\${arg}`;
        }
      }
    }
    if (joined === undefined) return '.';

    let needsReplace = true;
    let slashCount = 0;
    if (isWinSep(firstPart.charCodeAt(0))) {
      ++slashCount;
      const firstLen = firstPart.length;
      if (firstLen > 1 && isWinSep(firstPart.charCodeAt(1))) {
        ++slashCount;
        if (firstLen > 2) {
          if (isWinSep(firstPart.charCodeAt(2))) ++slashCount;
          else needsReplace = false;
        }
      }
    }
    if (needsReplace) {
      while (slashCount < joined.length && isWinSep(joined.charCodeAt(slashCount))) {
        slashCount++;
      }
      if (slashCount >= 2) {
        joined = `\\${joined.slice(slashCount)}`;
      }
    }
    return win32.normalize(joined);
  },

  dirname(path) {
    validateString(path, 'path');
    const len = path.length;
    if (len === 0) return '.';
    const { rootEnd } = win32RootEnd(path);
    const actualRootEnd =
      rootEnd > 0
        ? (path.length > 1 && isWinSep(path.charCodeAt(0)) && isWinSep(path.charCodeAt(1))
            ? rootEnd - 1
            : rootEnd === 1
              ? 0
              : rootEnd - 1)
        : -1;

    let end = -1;
    let matchedSlash = true;
    const minIdx = rootEnd > 0 ? Math.max(1, rootEnd) : 0;
    if (rootEnd === len && rootEnd > 0) {
      return path;
    }
    for (let i = len - 1; i >= minIdx; --i) {
      if (isWinSep(path.charCodeAt(i))) {
        if (!matchedSlash) {
          end = i;
          break;
        }
      } else {
        matchedSlash = false;
      }
    }

    if (end === -1) {
      if (rootEnd === 0) return '.';
      if (actualRootEnd >= 0 && rootEnd === 1) return path.slice(0, 1);
      return path.slice(0, rootEnd);
    }
    return path.slice(0, end);
  },

  basename(path, suffix) {
    if (suffix !== undefined) validateString(suffix, 'ext');
    validateString(path, 'path');
    let start = 0;
    let end = -1;
    let matchedSlash = true;

    if (
      path.length >= 2 &&
      isWindowsDeviceRoot(path.charCodeAt(0)) &&
      path.charCodeAt(1) === 58 /* : */
    ) {
      start = 2;
    }

    for (let i = path.length - 1; i >= start; --i) {
      if (isWinSep(path.charCodeAt(i))) {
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
    if (suffix && suffix.length > 0 && base.endsWith(suffix) && suffix.length < base.length) {
      base = base.slice(0, base.length - suffix.length);
    }
    return base;
  },

  extname(path) {
    validateString(path, 'path');
    let start = 0;
    let startDot = -1;
    let startPart = 0;
    let end = -1;
    let matchedSlash = true;
    let preDotState = 0;

    if (
      path.length >= 2 &&
      path.charCodeAt(1) === 58 &&
      isWindowsDeviceRoot(path.charCodeAt(0))
    ) {
      start = startPart = 2;
    }

    for (let i = path.length - 1; i >= start; --i) {
      const code = path.charCodeAt(i);
      if (isWinSep(code)) {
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

    if (
      startDot === -1 ||
      end === -1 ||
      preDotState === 0 ||
      (preDotState === 1 && startDot === end - 1 && startDot === startPart + 1)
    ) {
      return '';
    }
    return path.slice(startDot, end);
  },

  relative(from, to) {
    validateString(from, 'from');
    validateString(to, 'to');
    if (from === to) return '';

    const fromOrig = win32.resolve(from);
    const toOrig = win32.resolve(to);
    if (fromOrig === toOrig) return '';

    const fromLower = fromOrig.toLowerCase();
    const toLower = toOrig.toLowerCase();
    if (fromLower === toLower) return '';

    const trim = (s) => {
      let start = 0;
      while (start < s.length && s.charCodeAt(start) === 92) start++;
      let end = s.length;
      while (end > start && s.charCodeAt(end - 1) === 92) end--;
      return s.slice(start, end);
    };

    const fromParts = trim(fromOrig).split('\\').filter(Boolean);
    const toParts = trim(toOrig).split('\\').filter(Boolean);
    const fromPartsLower = trim(fromLower).split('\\').filter(Boolean);
    const toPartsLower = trim(toLower).split('\\').filter(Boolean);

    if (fromPartsLower[0] !== toPartsLower[0]) {
      return toOrig;
    }

    const length = Math.min(fromPartsLower.length, toPartsLower.length);
    let samePartsLength = length;
    for (let i = 1; i < length; i++) {
      if (fromPartsLower[i] !== toPartsLower[i]) {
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
    return outputParts.join('\\');
  },

  parse(path) {
    validateString(path, 'path');
    if (path.length === 0) {
      return { root: '', dir: '', base: '', ext: '', name: '' };
    }
    const { rootEnd } = win32RootEnd(path);
    const root = rootEnd > 0 ? path.slice(0, rootEnd) : '';
    const base = win32.basename(path);
    const ext = win32.extname(path);
    const name = ext.length > 0 ? base.slice(0, base.length - ext.length) : base;

    let dir = '';
    if (path.length > rootEnd) {
      const restDir = win32.dirname(path);
      dir = restDir === '.' && !path.startsWith('.') && rootEnd === 0 ? '' : restDir;
    } else if (rootEnd > 0) {
      dir = root;
    }
    return { root, dir, base, ext, name };
  },

  format(pathObject) {
    if (pathObject === null || typeof pathObject !== 'object') {
      throw new TypeError('The "pathObject" argument must be of type Object');
    }
    const dir = pathObject.dir || pathObject.root || '';
    const base = pathObject.base || `${pathObject.name || ''}${pathObject.ext || ''}`;
    if (!dir) return base;
    return dir === pathObject.root ? `${dir}${base}` : `${dir}\\${base}`;
  },

  toNamespacedPath(path) {
    if (typeof path !== 'string' || path.length === 0) return path;
    const resolved = win32.resolve(path);
    if (resolved.length <= 2) return path;
    if (resolved.charCodeAt(0) === 92 && resolved.charCodeAt(1) === 92) {
      if (resolved.charCodeAt(2) !== 63 && resolved.charCodeAt(2) !== 46) {
        return `\\\\?\\UNC\\${resolved.slice(2)}`;
      }
      return path;
    }
    if (isWindowsDeviceRoot(resolved.charCodeAt(0)) && resolved.charCodeAt(1) === 58 && resolved.charCodeAt(2) === 92) {
      return `\\\\?\\${resolved}`;
    }
    return path;
  }
};

const activePath = isWindows ? Object.assign({}, win32) : Object.assign({}, posix);
activePath.posix = posix;
activePath.win32 = win32;

module.exports = activePath;
