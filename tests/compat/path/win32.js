const assert = require('node:assert');
const path = require('node:path');
const win32 = path.win32;

const results = [
  win32.sep,
  win32.delimiter,
  win32.isAbsolute('C:\\foo\\bar'),
  win32.isAbsolute('C:/foo/bar'),
  win32.isAbsolute('C:foo'),
  win32.isAbsolute('\\\\server\\share\\file'),
  win32.isAbsolute('foo\\bar'),
  win32.normalize('C:\\temp\\\\foo\\bar\\..\\'),
  win32.normalize('C:/a/b/../c'),
  win32.normalize('\\\\server\\share\\a\\b\\..'),
  win32.join('C:\\foo', 'bar', 'baz\\asdf', 'quux', '..'),
  win32.join('\\\\server\\share', 'foo', 'bar\\..'),
  win32.resolve('C:\\foo\\bar', './baz'),
  win32.resolve('C:\\a\\b', '\\c\\d'),
  win32.dirname('C:\\foo\\bar\\baz.txt'),
  win32.dirname('C:\\foo'),
  win32.dirname('C:\\'),
  win32.basename('C:\\foo\\bar\\baz.txt', '.txt'),
  win32.basename('C:\\'),
  win32.extname('C:\\dir\\index.coffee.md'),
  win32.extname('C:file.ts'),
  win32.relative('C:\\orandea\\test\\aaa', 'C:\\orandea\\impl\\bbb'),
  win32.relative('C:\\foo\\BAR', 'c:\\foo\\bar\\baz'),
  win32.relative('C:\\foo', 'D:\\bar'),
  win32.toNamespacedPath('C:\\foo\\bar'),
  win32.toNamespacedPath('\\\\server\\share\\file'),
  JSON.stringify(win32.parse('C:\\path\\dir\\file.txt')),
  JSON.stringify(win32.parse('\\\\host\\share\\dir\\file.txt')),
  win32.format({ root: 'C:\\', dir: 'C:\\path\\dir', base: 'file.txt' }),
  win32.format({ root: 'C:\\', base: 'file.txt' }),
];

for (const item of results) {
  console.log(String(item));
}

assert.strictEqual(win32.isAbsolute('C:\\foo'), true);
assert.strictEqual(win32.isAbsolute('C:foo'), false);
assert.strictEqual(win32.sep, '\\');
assert.strictEqual(win32.delimiter, ';');
