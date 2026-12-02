const assert = require('node:assert');
const tty = require('node:tty');

// Verify stdout.write does not append newlines
process.stdout.write('hello ');
process.stdout.write('world\n');
process.stdout.write(Buffer.from('buf-out\n'));

// Verify stderr.write goes to stderr without extra newlines
process.stderr.write('err ');
process.stderr.write('line\n');
console.error('console-err-msg');
console.warn('console-warn-msg');

// Differential harness pipes stdout and stderr, so TTY detection must reflect non-TTY
assert.strictEqual(tty.isatty(1), false);
assert.strictEqual(tty.isatty(2), false);
assert.strictEqual(tty.isatty(999), false);
assert.strictEqual(tty.isatty('not-an-fd'), false);
assert.strictEqual(process.stdout.isTTY, undefined);
assert.strictEqual(process.stderr.isTTY, undefined);
