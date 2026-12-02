// Built-in node:dns implementation for KodKodJS

function parseOptions(options) {
  let family = 0;
  let all = false;
  let hints = 0;
  let verbatim = true;

  if (typeof options === 'number') {
    family = options;
  } else if (typeof options === 'object' && options !== null) {
    if (options.family !== undefined) family = Number(options.family) || 0;
    if (options.all !== undefined) all = Boolean(options.all);
    if (options.verbatim !== undefined) verbatim = Boolean(options.verbatim);
  }

  return { family, all, hints, verbatim };
}

function createDnsError(code, message, hostname) {
  const err = new Error(message || `${code}: getaddrinfo ${code} ${hostname || ''}`);
  err.code = code;
  err.hostname = hostname;
  return err;
}

if (!globalThis.__kod_pending_dns_lookups) {
  globalThis.__kod_pending_dns_lookups = new Map();
}
let __nextDnsReqId = 1;

globalThis.__kod_dispatch_dns_result = function(ev) {
  const cb = globalThis.__kod_pending_dns_lookups.get(ev.id);
  if (!cb) return;
  globalThis.__kod_pending_dns_lookups.delete(ev.id);
  cb(ev);
};

const dns = {
  NODATA: 'ENODATA',
  FORMERR: 'EFORMERR',
  SERVFAIL: 'ESERVFAIL',
  NOTFOUND: 'ENOTFOUND',
  NOTIMP: 'ENOTIMP',
  REFUSED: 'EREFUSED',
  BADQUERY: 'EBADQUERY',
  TIMEOUT: 'ETIMEOUT',

  lookup(hostname, options, callback) {
    if (typeof options === 'function') {
      callback = options;
      options = {};
    }
    if (typeof callback !== 'function') {
      throw new TypeError('Callback must be a function');
    }

    if (!hostname) {
      setTimeout(() => callback(null, null, 4), 0);
      return;
    }

    const { family, all } = parseOptions(options);
    const id = __nextDnsReqId++;
    const hostStr = String(hostname);

    if (typeof __kod_dns_lookup_async === 'function') {
      globalThis.__kod_pending_dns_lookups.set(id, (ev) => {
        if (ev.error || !ev.entries || ev.entries.length === 0) {
          const code = ev.error && ev.error.startsWith('ENODATA') ? 'ENODATA' : 'ENOTFOUND';
          callback(createDnsError(code, ev.error || `getaddrinfo ENOTFOUND ${hostStr}`, hostStr));
          return;
        }
        if (all) {
          callback(null, ev.entries);
        } else {
          callback(null, ev.entries[0].address, ev.entries[0].family);
        }
      });
      __kod_dns_lookup_async(id, hostStr, family);
      return;
    }

    setTimeout(() => {
      try {
        const raw = typeof __kod_dns_lookup === 'function' ? __kod_dns_lookup(hostStr, family) : null;
        if (!raw) {
          callback(createDnsError('ENOTFOUND', `getaddrinfo ENOTFOUND ${hostStr}`, hostStr));
          return;
        }

        const entries = JSON.parse(raw);
        if (!entries || entries.length === 0) {
          callback(createDnsError('ENOTFOUND', `getaddrinfo ENOTFOUND ${hostStr}`, hostStr));
          return;
        }

        if (all) {
          callback(null, entries);
        } else {
          callback(null, entries[0].address, entries[0].family);
        }
      } catch (err) {
        callback(createDnsError('ENOTFOUND', err.message, hostStr));
      }
    }, 0);
  },

  resolve4(hostname, options, callback) {
    if (typeof options === 'function') {
      callback = options;
      options = {};
    }
    dns.lookup(hostname, { family: 4, all: true }, (err, results) => {
      if (err) return callback(err);
      callback(null, results.map(r => r.address));
    });
  },

  resolve6(hostname, options, callback) {
    if (typeof options === 'function') {
      callback = options;
      options = {};
    }
    dns.lookup(hostname, { family: 6, all: true }, (err, results) => {
      if (err) return callback(err);
      callback(null, results.map(r => r.address));
    });
  },

  resolve(hostname, rrtype, callback) {
    if (typeof rrtype === 'function') {
      callback = rrtype;
      rrtype = 'A';
    }
    const type = String(rrtype || 'A').toUpperCase();
    if (type === 'AAAA') {
      return dns.resolve6(hostname, callback);
    }
    return dns.resolve4(hostname, callback);
  }
};

dns.promises = {
  lookup(hostname, options) {
    return new Promise((resolve, reject) => {
      dns.lookup(hostname, options, (err, address, family) => {
        if (err) reject(err);
        else if (typeof address === 'object') resolve(address);
        else resolve({ address, family });
      });
    });
  },

  resolve4(hostname, options) {
    return new Promise((resolve, reject) => {
      dns.resolve4(hostname, options, (err, addresses) => {
        if (err) reject(err);
        else resolve(addresses);
      });
    });
  },

  resolve6(hostname, options) {
    return new Promise((resolve, reject) => {
      dns.resolve6(hostname, options, (err, addresses) => {
        if (err) reject(err);
        else resolve(addresses);
      });
    });
  },

  resolve(hostname, rrtype) {
    return new Promise((resolve, reject) => {
      dns.resolve(hostname, rrtype, (err, records) => {
        if (err) reject(err);
        else resolve(records);
      });
    });
  }
};

module.exports = dns;
module.exports.default = dns;
module.exports.promises = dns.promises;
