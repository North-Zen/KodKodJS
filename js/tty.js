// Built-in node:tty implementation for KodKodJS
const { Readable, Writable } = require('node:stream');

function isatty(fd) {
  if (typeof __kod_isatty === 'function') {
    return Boolean(__kod_isatty(fd));
  }
  return false;
}

class ReadStream extends Readable {
  constructor(fd, options) {
    super(options);
    this.isTTY = isatty(fd);
    this.fd = fd;
  }
}

class WriteStream extends Writable {
  constructor(fd, options) {
    super(options);
    this.isTTY = isatty(fd);
    this.fd = fd;
    this.columns = 80;
    this.rows = 24;
  }
}

module.exports = {
  isatty,
  ReadStream,
  WriteStream
};
