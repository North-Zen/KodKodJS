function normalizeParams(params) {
  if (params.length === 1 && Array.isArray(params[0])) {
    return params[0];
  }
  return params;
}

function checkResult(raw) {
  const res = JSON.parse(raw);
  if (res && res.__error) {
    throw new Error(res.__error);
  }
  return res;
}

class Statement {
  constructor(db, sql) {
    this._db = db;
    this._sql = String(sql);
    this._closed = false;
  }

  _ensureOpen() {
    if (this._closed || this._db._closed) {
      throw new Error('SQLite statement or database is closed');
    }
  }

  run(...params) {
    this._ensureOpen();
    const p = JSON.stringify(normalizeParams(params));
    return checkResult(__kod_sqlite_run(this._db._id, this._sql, p));
  }

  get(...params) {
    this._ensureOpen();
    const p = JSON.stringify(normalizeParams(params));
    return checkResult(__kod_sqlite_get(this._db._id, this._sql, p));
  }

  all(...params) {
    this._ensureOpen();
    const p = JSON.stringify(normalizeParams(params));
    return checkResult(__kod_sqlite_all(this._db._id, this._sql, p));
  }

  finalize() {
    this._closed = true;
  }

  close() {
    this._closed = true;
  }
}

class Database {
  constructor(filename = ':memory:') {
    const res = checkResult(__kod_sqlite_open(String(filename)));
    this._id = res.id;
    this._closed = false;
    this.filename = String(filename);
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
