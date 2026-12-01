const path = require('node:path');

console.log(path.posix.join('/foo', 'bar', 'baz/asdf', 'quux', '..'));
console.log(path.posix.resolve('/foo/bar', './baz'));
console.log(path.posix.basename('/foo/bar/baz.txt', '.txt'));
console.log(path.posix.dirname('/foo/bar/baz.txt'));
console.log(path.posix.extname('index.coffee.md'));
