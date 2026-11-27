const _entries = [];
const _observers = new Set();

class PerformanceEntry {
  constructor(name, entryType, startTime, duration, detail = null) {
    this.name = String(name);
    this.entryType = entryType;
    this.startTime = startTime;
    this.duration = duration;
    this.detail = detail;
  }

  toJSON() {
    return {
      name: this.name,
      entryType: this.entryType,
      startTime: this.startTime,
      duration: this.duration,
      detail: this.detail,
    };
  }
}

class PerformanceObserverEntryList {
  constructor(entries) {
    this._entries = entries;
  }

  getEntries() {
    return this._entries.slice();
  }

  getEntriesByName(name, type) {
    return this._entries.filter(
      (e) => e.name === name && (type === undefined || e.entryType === type)
    );
  }

  getEntriesByType(type) {
    return this._entries.filter((e) => e.entryType === type);
  }
}

class PerformanceObserver {
  constructor(callback) {
    if (typeof callback !== 'function') {
      throw new TypeError('PerformanceObserver callback must be a function');
    }
    this._callback = callback;
    this._entryTypes = new Set();
    this._records = [];
  }

  observe(options = {}) {
    if (options.type) {
      this._entryTypes.add(options.type);
    }
    if (Array.isArray(options.entryTypes)) {
      for (const t of options.entryTypes) {
        this._entryTypes.add(t);
      }
    }
    _observers.add(this);
    if (options.buffered) {
      const matching = _entries.filter((e) => this._entryTypes.has(e.entryType));
      if (matching.length > 0) {
        this._notify(matching);
      }
    }
  }

  disconnect() {
    _observers.delete(this);
    this._entryTypes.clear();
    this._records = [];
  }

  takeRecords() {
    const out = this._records.slice();
    this._records = [];
    return out;
  }

  _notify(entries) {
    const list = new PerformanceObserverEntryList(entries);
    queueMicrotask(() => {
      try {
        this._callback(list, this);
      } catch (_) {}
    });
  }
}

function _recordEntry(entry) {
  _entries.push(entry);
  for (const obs of _observers) {
    if (obs._entryTypes.has(entry.entryType)) {
      obs._notify([entry]);
    }
  }
}

function _findMarkTime(markName) {
  for (let i = _entries.length - 1; i >= 0; i--) {
    if (_entries[i].entryType === 'mark' && _entries[i].name === markName) {
      return _entries[i].startTime;
    }
  }
  throw new Error(`The mark '${markName}' does not exist.`);
}

const _timeOrigin = Date.now() - __kod_now();

const performance = {
  get timeOrigin() {
    return _timeOrigin;
  },

  now() {
    return __kod_now();
  },

  mark(name, options = {}) {
    const startTime =
      options && typeof options.startTime === 'number'
        ? options.startTime
        : __kod_now();
    const detail = options && options.detail !== undefined ? options.detail : null;
    const entry = new PerformanceEntry(name, 'mark', startTime, 0, detail);
    _recordEntry(entry);
    return entry;
  },

  measure(name, startOrOptions, endMark) {
    let startTime = 0;
    let endTime = __kod_now();
    let detail = null;

    if (startOrOptions && typeof startOrOptions === 'object') {
      detail = startOrOptions.detail !== undefined ? startOrOptions.detail : null;
      if (typeof startOrOptions.start === 'number') {
        startTime = startOrOptions.start;
      } else if (typeof startOrOptions.start === 'string') {
        startTime = _findMarkTime(startOrOptions.start);
      }
      if (typeof startOrOptions.end === 'number') {
        endTime = startOrOptions.end;
      } else if (typeof startOrOptions.end === 'string') {
        endTime = _findMarkTime(startOrOptions.end);
      } else if (typeof startOrOptions.duration === 'number') {
        endTime = startTime + startOrOptions.duration;
      }
    } else {
      if (typeof startOrOptions === 'string') {
        startTime = _findMarkTime(startOrOptions);
      } else if (typeof startOrOptions === 'number') {
        startTime = startOrOptions;
      }
      if (typeof endMark === 'string') {
        endTime = _findMarkTime(endMark);
      } else if (typeof endMark === 'number') {
        endTime = endMark;
      }
    }

    const duration = Math.max(0, endTime - startTime);
    const entry = new PerformanceEntry(name, 'measure', startTime, duration, detail);
    _recordEntry(entry);
    return entry;
  },

  getEntries() {
    return _entries.slice();
  },

  getEntriesByName(name, type) {
    return _entries.filter(
      (e) => e.name === name && (type === undefined || e.entryType === type)
    );
  },

  getEntriesByType(type) {
    return _entries.filter((e) => e.entryType === type);
  },

  clearMarks(name) {
    for (let i = _entries.length - 1; i >= 0; i--) {
      if (_entries[i].entryType === 'mark' && (name === undefined || _entries[i].name === name)) {
        _entries.splice(i, 1);
      }
    }
  },

  clearMeasures(name) {
    for (let i = _entries.length - 1; i >= 0; i--) {
      if (_entries[i].entryType === 'measure' && (name === undefined || _entries[i].name === name)) {
        _entries.splice(i, 1);
      }
    }
  },
};

module.exports = {
  performance,
  PerformanceObserver,
  PerformanceEntry,
};
