// Built-in node:querystring implementation for KodKodJS

function unescape(str) {
  try {
    return decodeURIComponent(String(str).replace(/\+/g, ' '));
  } catch (_) {
    return String(str);
  }
}

function escape(str) {
  return encodeURIComponent(String(str));
}

function parse(str, sep = '&', eq = '=', options = {}) {
  const result = Object.create(null);
  if (typeof str !== 'string' || str.length === 0) {
    return result;
  }

  const decode = options.decodeURIComponent || unescape;
  const maxKeys = options.maxKeys !== undefined ? options.maxKeys : 1000;

  const pairs = str.split(sep);
  let count = 0;

  for (const pair of pairs) {
    if (maxKeys > 0 && count >= maxKeys) break;
    if (!pair) continue;

    const idx = pair.indexOf(eq);
    let key, val;

    if (idx !== -1) {
      key = decode(pair.slice(0, idx));
      val = decode(pair.slice(idx + eq.length));
    } else {
      key = decode(pair);
      val = '';
    }

    if (result[key] === undefined) {
      result[key] = val;
    } else if (Array.isArray(result[key])) {
      result[key].push(val);
    } else {
      result[key] = [result[key], val];
    }

    count++;
  }

  return result;
}

function stringify(obj, sep = '&', eq = '=', options = {}) {
  if (typeof obj !== 'object' || obj === null) {
    return '';
  }

  const encode = options.encodeURIComponent || escape;
  const fields = [];

  for (const [k, v] of Object.entries(obj)) {
    if (v === undefined) continue;

    const key = encode(k);

    if (Array.isArray(v)) {
      for (const item of v) {
        fields.push(`${key}${eq}${encode(item !== null && item !== undefined ? item : '')}`);
      }
    } else if (v === null) {
      fields.push(`${key}${eq}`);
    } else {
      fields.push(`${key}${eq}${encode(v)}`);
    }
  }

  return fields.join(sep);
}

module.exports = {
  parse,
  decode: parse,
  stringify,
  encode: stringify,
  escape,
  unescape
};
