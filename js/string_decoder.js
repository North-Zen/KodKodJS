// Built-in node:string_decoder implementation for KodKodJS
const { Buffer } = require('node:buffer');

class StringDecoder {
  constructor(encoding = 'utf8') {
    let enc = (encoding || 'utf8').toLowerCase().replace(/[-_]/g, '');
    if (enc !== 'utf8' && enc !== 'hex' && enc !== 'base64' && enc !== 'ascii' && enc !== 'latin1') {
      enc = 'utf8';
    }
    this.encoding = enc;
    this._buf = null;
  }

  write(buf) {
    if (!buf || buf.length === 0) return '';
    const buffer = Buffer.isBuffer(buf) ? buf : Buffer.from(buf);

    if (this.encoding === 'utf8') {
      let combined = buffer;
      if (this._buf && this._buf.length > 0) {
        combined = Buffer.concat([this._buf, buffer]);
        this._buf = null;
      }

      const len = combined.length;
      let trailingIncomplete = 0;
      for (let i = 1; i <= Math.min(3, len); i++) {
        const byte = combined[len - i];
        if ((byte & 0x80) === 0x00) {
          break;
        } else if ((byte & 0xC0) === 0xC0) {
          let expected = 2;
          if ((byte & 0xE0) === 0xE0) expected = 3;
          if ((byte & 0xF0) === 0xF0) expected = 4;
          if (i < expected) {
            trailingIncomplete = i;
          }
          break;
        }
      }

      if (trailingIncomplete > 0) {
        this._buf = combined.subarray(len - trailingIncomplete);
        return combined.subarray(0, len - trailingIncomplete).toString('utf8');
      }

      return combined.toString('utf8');
    }

    return buffer.toString(this.encoding);
  }

  end(buf) {
    let res = '';
    if (buf && buf.length > 0) {
      res = this.write(buf);
    }
    if (this._buf && this._buf.length > 0) {
      res += this._buf.toString(this.encoding);
      this._buf = null;
    }
    return res;
  }
}

module.exports = {
  StringDecoder
};
