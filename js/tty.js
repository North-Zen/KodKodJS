// Built-in node:tty implementation for KodKodJS
const { Readable, Writable } = require('node:stream');

function isatty(fd) {
  return fd === 0 || fd === 1 || fd === 2;
}

class ReadStream extends Readable {
  constructor(fd, options) {
    super(options);
    this.isTTY = true;
    this.fd = fd;
  }
}

class WriteStream extends Writable {
  constructor(fd, options) {
    super(options);
    this.isTTY = true;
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
