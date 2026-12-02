function encodeSqliteValue(v) {
  if (typeof v === 'bigint') {
    return { __kod_sqlite_type: 'bigint', value: v.toString() };
  }
  if (typeof Buffer !== 'undefined' && Buffer.isBuffer(v)) {
    return { __kod_sqlite_type: 'blob', hex: v.toString('hex') };
  }
  if (v instanceof Uint8Array) {
    return { __kod_sqlite_type: 'blob', hex: Buffer.from(v.buffer, v.byteOffset, v.byteLength).toString('hex') };
  }
  if (ArrayBuffer.isView(v)) {
    return { __kod_sqlite_type: 'blob', hex: Buffer.from(v.buffer, v.byteOffset, v.byteLength).toString('hex') };
  }
  if (v instanceof ArrayBuffer) {
    return { __kod_sqlite_type: 'blob', hex: Buffer.from(v).toString('hex') };
  }
  return v;
}

function decodeSqliteValue(v, readBigInts) {
  if (v && typeof v === 'object' && !Array.isArray(v)) {
    if (v.__kod_sqlite_type === 'blob') {
      const hexStr = typeof v.hex === 'string' ? v.hex : '';
      const buf = Buffer.from(hexStr, 'hex');
      return new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
    }
    if (v.__kod_sqlite_type === 'bigint') {
      return BigInt(v.value);
    }
    const out = {};
    for (const [k, val] of Object.entries(v)) {
      out[k] = decodeSqliteValue(val, readBigInts);
    }
    return out;
  }
  if (Array.isArray(v)) {
    return v.map((item) => decodeSqliteValue(item, readBigInts));
  }
  if (readBigInts && typeof v === 'number' && Number.isInteger(v)) {
    return BigInt(v);
  }
  return v;
}

function normalizeParams(params) {
  const list = params.length === 1 && Array.isArray(params[0]) ? params[0] : params;
  return list.map(encodeSqliteValue);
}

function checkResult(raw, readBigInts = false) {
  const res = JSON.parse(raw);
  if (res && res.__error) {
    throw new Error(res.__error);
  }
  return decodeSqliteValue(res, readBigInts);
}

class Statement {
  constructor(db, sql) {
    this._db = db;
    this._sql = String(sql);
    this._closed = false;
    this._readBigInts = Boolean(db && db._readBigInts);
  }

  setReadBigInts(readBigInts) {
    this._readBigInts = Boolean(readBigInts);
  }

  _ensureOpen() {
    if (this._closed || this._db._closed) {
      throw new Error('SQLite statement or database is closed');
    }
  }

  run(...params) {
    this._ensureOpen();
    const p = JSON.stringify(normalizeParams(params));
    return checkResult(__kod_sqlite_run(this._db._id, this._sql, p), this._readBigInts);
  }

  get(...params) {
    this._ensureOpen();
    const p = JSON.stringify(normalizeParams(params));
    return checkResult(__kod_sqlite_get(this._db._id, this._sql, p), this._readBigInts);
  }

  all(...params) {
    this._ensureOpen();
    const p = JSON.stringify(normalizeParams(params));
    return checkResult(__kod_sqlite_all(this._db._id, this._sql, p), this._readBigInts);
  }

  finalize() {
    this._closed = true;
  }

  close() {
    this._closed = true;
  }
}

class Database {
  constructor(filename = ':memory:', options = {}) {
    const res = checkResult(__kod_sqlite_open(String(filename)));
    this._id = res.id;
    this._closed = false;
    this.filename = String(filename);
    this._readBigInts = Boolean(options && options.readBigInts);
  }

  _ensureOpen() {
    if (this._closed) {
      throw new Error('SQLite database is closed');
    }
  }

  exec(sql) {
    this._ensureOpen();
    checkResult(__kod_sqlite_exec(this._id, String(sql)));
    return this;
  }

  run(sql, ...params) {
    return this.prepare(sql).run(...params);
  }

  prepare(sql) {
    this._ensureOpen();
    return new Statement(this, sql);
  }

  query(sql) {
    return this.prepare(sql);
  }

  close() {
    if (!this._closed) {
      this._closed = true;
      __kod_sqlite_close(this._id);
    }
  }
}

module.exports = {
  Database,
  DatabaseSync: Database,
  Statement,
  default: Database,
};
