// Built-in node:url and WHATWG URL implementation for KodKodJS

class URLSearchParams {
  constructor(init) {
    this._entries = [];
    this._urlInstance = null;

    if (!init) return;

    if (typeof init === 'string') {
      let str = init;
      if (str.startsWith('?')) str = str.slice(1);
      if (!str) return;
      const pairs = str.split('&');
      for (const pair of pairs) {
        if (!pair) continue;
        const idx = pair.indexOf('=');
        if (idx === -1) {
          const k = decodeSafe(pair.replace(/\+/g, ' '));
          this._entries.push([k, '']);
        } else {
          const k = decodeSafe(pair.slice(0, idx).replace(/\+/g, ' '));
          const v = decodeSafe(pair.slice(idx + 1).replace(/\+/g, ' '));
          this._entries.push([k, v]);
        }
      }
    } else if (init instanceof URLSearchParams) {
      this._entries = init._entries.map(e => [e[0], e[1]]);
    } else if (Array.isArray(init)) {
      for (const item of init) {
        if (Array.isArray(item) && item.length >= 2) {
          this._entries.push([String(item[0]), String(item[1])]);
        }
      }
    } else if (typeof init === 'object' && init !== null) {
      for (const [k, v] of Object.entries(init)) {
        this._entries.push([String(k), String(v)]);
      }
    }
  }

  append(name, value) {
    this._entries.push([String(name), String(value)]);
    this._updateUrl();
  }

  delete(name) {
    const s = String(name);
    this._entries = this._entries.filter(e => e[0] !== s);
    this._updateUrl();
  }

  get(name) {
    const s = String(name);
    const found = this._entries.find(e => e[0] === s);
    return found ? found[1] : null;
  }

  getAll(name) {
    const s = String(name);
    return this._entries.filter(e => e[0] === s).map(e => e[1]);
  }

  has(name) {
    const s = String(name);
    return this._entries.some(e => e[0] === s);
  }

  set(name, value) {
    const s = String(name);
    const val = String(value);
    const idx = this._entries.findIndex(e => e[0] === s);
    if (idx !== -1) {
      this._entries[idx][1] = val;
      this._entries = this._entries.filter((e, i) => i === idx || e[0] !== s);
    } else {
      this._entries.push([s, val]);
    }
    this._updateUrl();
  }

  sort() {
    this._entries.sort((a, b) => a[0].localeCompare(b[0]));
    this._updateUrl();
  }

  forEach(callback, thisArg) {
    for (const [k, v] of this._entries) {
      callback.call(thisArg, v, k, this);
    }
  }

  *keys() { for (const [k] of this._entries) yield k; }
  *values() { for (const [, v] of this._entries) yield v; }
  *entries() { for (const [k, v] of this._entries) yield [k, v]; }
  [Symbol.iterator]() { return this.entries(); }

  toString() {
    return this._entries
      .map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`)
      .join('&');
  }

  _updateUrl() {
    if (this._urlInstance) {
      this._urlInstance._syncFromSearchParams();
    }
  }
}

function decodeSafe(str) {
  try {
    return decodeURIComponent(str);
  } catch (_) {
    return str;
  }
}

// WHATWG URL Class
class URL {
  constructor(input, base) {
    if (input === null || input === undefined) {
      throw new TypeError(`Invalid URL: ${input}`);
    }
    const inputStr = String(input);

    let resolved = inputStr;
    if (base !== undefined) {
      const baseObj = base instanceof URL ? base : new URL(String(base));
      resolved = resolveUrl(inputStr, baseObj);
    }

    this._raw = {};
    this._searchParams = null;
    this._parse(resolved);
  }

  _parse(urlStr) {
    // Basic URL regex parser
    // protocol://[username:password@]host[:port]/pathname[?search][#hash]
    const match = urlStr.match(/^(?:([a-zA-Z][a-zA-Z0-9+.-]*):)?(?:\/\/([^/?#]*))?([^?#]*)(?:\?([^#]*))?(?:#(.*))?$/);
    if (!match) {
      throw new TypeError(`Invalid URL: ${urlStr}`);
    }

    const protocol = match[1] ? match[1].toLowerCase() + ':' : '';
    if (!protocol && !urlStr.startsWith('/')) {
      throw new TypeError(`Invalid URL: ${urlStr}`);
    }

    let authority = match[2] || '';
    let username = '';
    let password = '';
    let host = '';
    let hostname = '';
    let port = '';

    if (authority) {
      const atIdx = authority.indexOf('@');
      if (atIdx !== -1) {
        const userinfo = authority.slice(0, atIdx);
        authority = authority.slice(atIdx + 1);
        const colonIdx = userinfo.indexOf(':');
        if (colonIdx !== -1) {
          username = userinfo.slice(0, colonIdx);
          password = userinfo.slice(colonIdx + 1);
        } else {
          username = userinfo;
        }
      }

      host = authority.toLowerCase();
      // Parse port
      if (host.startsWith('[')) {
        // IPv6
        const closingBracket = host.indexOf(']');
        if (closingBracket !== -1) {
          hostname = host.slice(0, closingBracket + 1);
          const portPart = host.slice(closingBracket + 1);
          if (portPart.startsWith(':')) {
            port = portPart.slice(1);
          }
        } else {
          hostname = host;
        }
      } else {
        const colonIdx = host.indexOf(':');
        if (colonIdx !== -1) {
          hostname = host.slice(0, colonIdx);
          port = host.slice(colonIdx + 1);
        } else {
          hostname = host;
        }
      }
    }

    let pathname = match[3] || '/';
    if (!pathname.startsWith('/') && protocol) pathname = '/' + pathname;

    const search = match[4] !== undefined ? '?' + match[4] : '';
    const hash = match[5] !== undefined ? '#' + match[5] : '';

    this._raw = {
      protocol,
      username,
      password,
      host,
      hostname,
      port,
      pathname,
      search,
      hash
    };

    this._searchParams = new URLSearchParams(search);
    this._searchParams._urlInstance = this;
  }

  _syncFromSearchParams() {
    const s = this._searchParams.toString();
    this._raw.search = s ? '?' + s : '';
  }

  get href() {
    let out = this._raw.protocol ? this._raw.protocol + '//' : '';
    if (this._raw.username || this._raw.password) {
      out += encodeURIComponent(this._raw.username);
      if (this._raw.password) out += ':' + encodeURIComponent(this._raw.password);
      out += '@';
    }
    out += this._raw.host;
    out += this._raw.pathname;
    out += this._raw.search;
    out += this._raw.hash;
    return out;
  }

  set href(val) {
    this._parse(String(val));
  }

  get origin() {
    if (!this._raw.protocol || !this._raw.host) return 'null';
    return `${this._raw.protocol}//${this._raw.host}`;
  }

  get protocol() { return this._raw.protocol; }
  set protocol(val) {
    let p = String(val).toLowerCase();
    if (!p.endsWith(':')) p += ':';
    this._raw.protocol = p;
  }

  get username() { return this._raw.username; }
  set username(val) { this._raw.username = String(val); }

  get password() { return this._raw.password; }
  set password(val) { this._raw.password = String(val); }

  get host() { return this._raw.host; }
  set host(val) {
    this._raw.host = String(val).toLowerCase();
    const colon = this._raw.host.indexOf(':');
    if (colon !== -1) {
      this._raw.hostname = this._raw.host.slice(0, colon);
      this._raw.port = this._raw.host.slice(colon + 1);
    } else {
      this._raw.hostname = this._raw.host;
      this._raw.port = '';
    }
  }

  get hostname() { return this._raw.hostname; }
  set hostname(val) {
    this._raw.hostname = String(val).toLowerCase();
    this._raw.host = this._raw.port ? `${this._raw.hostname}:${this._raw.port}` : this._raw.hostname;
  }

  get port() { return this._raw.port; }
  set port(val) {
    const p = String(val).trim();
    this._raw.port = p;
    this._raw.host = p ? `${this._raw.hostname}:${p}` : this._raw.hostname;
  }

  get pathname() { return this._raw.pathname; }
  set pathname(val) {
    let p = String(val);
    if (!p.startsWith('/')) p = '/' + p;
    this._raw.pathname = p;
  }

  get search() { return this._raw.search; }
  set search(val) {
    let s = String(val);
    if (s && !s.startsWith('?')) s = '?' + s;
    this._raw.search = s;
    this._searchParams = new URLSearchParams(s);
    this._searchParams._urlInstance = this;
  }

  get searchParams() { return this._searchParams; }

  get hash() { return this._raw.hash; }
  set hash(val) {
    let h = String(val);
    if (h && !h.startsWith('#')) h = '#' + h;
    this._raw.hash = h;
  }

  toString() { return this.href; }
  toJSON() { return this.href; }
}

function resolveUrl(relative, baseObj) {
  if (relative.includes('://')) return relative;
  const baseHref = baseObj.href;

  if (relative.startsWith('//')) {
    return baseObj.protocol + relative;
  }
  if (relative.startsWith('/')) {
    return baseObj.origin + relative;
  }
  if (relative.startsWith('?')) {
    return baseObj.origin + baseObj.pathname + relative;
  }
  if (relative.startsWith('#')) {
    return baseObj.origin + baseObj.pathname + baseObj.search + relative;
  }

  const basePath = baseObj.pathname.slice(0, baseObj.pathname.lastIndexOf('/') + 1);
  return baseObj.origin + basePath + relative;
}

// Legacy Node.js URL API (parse, format, resolve)
function parse(urlStr, parseQueryString = false, slashesDenoteHost = false) {
  if (typeof urlStr !== 'string') {
    throw new TypeError('Parameter "url" must be a string, not ' + typeof urlStr);
  }

  // Handle relative urls without protocol (e.g. '/users?name=test#top')
  let dummyBase = null;
  let isRelative = false;
  if (!urlStr.includes('://')) {
    isRelative = true;
    dummyBase = 'http://localhost';
  }

  try {
    const u = isRelative ? new URL(urlStr, dummyBase) : new URL(urlStr);
    let query = u.search ? u.search.slice(1) : (parseQueryString ? {} : null);
    if (parseQueryString && u.search) {
      const q = Object.create(null);
      for (const [k, v] of u.searchParams.entries()) {
        if (q[k] === undefined) {
          q[k] = v;
        } else if (Array.isArray(q[k])) {
          q[k].push(v);
        } else {
          q[k] = [q[k], v];
        }
      }
      query = q;
    }

    const pathname = u.pathname;
    const search = u.search || null;
    const path = pathname + (search || '');

    return {
      protocol: isRelative ? null : u.protocol,
      slashes: isRelative ? null : true,
      auth: (u.username || u.password) ? (u.username + (u.password ? ':' + u.password : '')) : null,
      host: isRelative ? null : u.host,
      port: (isRelative || !u.port) ? null : u.port,
      hostname: isRelative ? null : u.hostname,
      hash: u.hash || null,
      search: search,
      query: query,
      pathname: pathname,
      path: path,
      href: isRelative ? (path + (u.hash || '')) : u.href
    };
  } catch (err) {
    return {
      pathname: urlStr,
      path: urlStr,
      href: urlStr
    };
  }
}

function format(urlObj) {
  if (typeof urlObj === 'string') return urlObj;
  if (!urlObj) return '';

  let out = '';
  if (urlObj.protocol) {
    out += urlObj.protocol + (urlObj.protocol.endsWith(':') ? '' : ':');
    if (urlObj.slashes || urlObj.host || urlObj.hostname) out += '//';
  }
  if (urlObj.auth) {
    out += urlObj.auth + '@';
  }
  if (urlObj.host) {
    out += urlObj.host;
  } else if (urlObj.hostname) {
    out += urlObj.hostname;
    if (urlObj.port) out += ':' + urlObj.port;
  }
  if (urlObj.pathname) {
    out += urlObj.pathname.startsWith('/') ? urlObj.pathname : '/' + urlObj.pathname;
  }
  if (urlObj.search) {
    out += urlObj.search.startsWith('?') ? urlObj.search : '?' + urlObj.search;
  } else if (urlObj.query) {
    if (typeof urlObj.query === 'object') {
      const sp = new URLSearchParams(urlObj.query);
      out += '?' + sp.toString();
    } else {
      out += '?' + String(urlObj.query);
    }
  }
  if (urlObj.hash) {
    out += urlObj.hash.startsWith('#') ? urlObj.hash : '#' + urlObj.hash;
  }
  return out;
}

function resolve(from, to) {
  const base = new URL(from, 'http://localhost');
  const res = new URL(to, base);
  return res.href.replace(/^http:\/\/localhost/, '');
}

function fileURLToPath(fileUrl) {
  const u = fileUrl instanceof URL ? fileUrl : new URL(fileUrl);
  if (u.protocol !== 'file:') {
    throw new TypeError('The URL must be of scheme file');
  }
  return decodeURIComponent(u.pathname);
}

function pathToFileURL(filePath) {
  let resolved = filePath;
  if (!resolved.startsWith('/')) {
    resolved = '/' + resolved;
  }
  return new URL('file://' + encodeURI(resolved));
}

module.exports = {
  URL,
  URLSearchParams,
  parse,
  format,
  resolve,
  fileURLToPath,
  pathToFileURL
};
