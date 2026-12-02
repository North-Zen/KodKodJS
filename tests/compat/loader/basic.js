const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

async function main() {
  // 1. Package exports priority, subpath exports, require vs import, require.resolve, module.require, require.main
  const tmpDir = path.join(os.tmpdir(), 'kod-loader-' + process.pid + '-' + Date.now());
  fs.mkdirSync(tmpDir, { recursive: true });
  try {
    const nmDir = path.join(tmpDir, 'node_modules');
    const pkgADir = path.join(nmDir, 'pkg-a');
    fs.mkdirSync(path.join(pkgADir, 'lib'), { recursive: true });
    fs.writeFileSync(
      path.join(pkgADir, 'package.json'),
      JSON.stringify({
        name: 'pkg-a',
        main: './main-fallback.js',
        exports: {
          '.': {
            import: './esm-only.mjs',
            require: './lib/entry.js',
          },
          './sub': {
            require: './lib/sub.js',
          },
          './utils/*': {
            require: './lib/*.js',
          },
          './import-only': {
            import: './esm-only.mjs',
          },
        },
      })
    );
    fs.writeFileSync(path.join(pkgADir, 'main-fallback.js'), 'module.exports = "MAIN_WRONG";');
    fs.writeFileSync(path.join(pkgADir, 'esm-only.mjs'), 'export default "ESM_WRONG";');
    fs.writeFileSync(path.join(pkgADir, 'lib', 'entry.js'), 'module.exports = { kind: "exports-dot" };');
    fs.writeFileSync(path.join(pkgADir, 'lib', 'sub.js'), 'module.exports = { kind: "sub" };');
    fs.writeFileSync(path.join(pkgADir, 'lib', 'helper.js'), 'module.exports = { kind: "wild-helper" };');
    fs.writeFileSync(
      path.join(tmpDir, 'child.js'),
      [
        'module.exports = {',
        '  isMain: require.main === module,',
        '  viaModuleRequire: module.require("./leaf"),',
        '};',
      ].join('\n')
    );
    fs.writeFileSync(path.join(tmpDir, 'leaf.js'), 'module.exports = "leaf-ok";');
    fs.writeFileSync(
      path.join(tmpDir, 'runner.js'),
      [
        'const assert = require("node:assert/strict");',
        'const fs = require("node:fs");',
        'const path = require("node:path");',
        'assert.notEqual(require.main, module);',
        'assert.deepEqual(require("pkg-a"), { kind: "exports-dot" });',
        'assert.deepEqual(require("pkg-a/sub"), { kind: "sub" });',
        'assert.deepEqual(require("pkg-a/utils/helper"), { kind: "wild-helper" });',
        'assert.equal(require.resolve("pkg-a"), path.join(__dirname, "node_modules/pkg-a/lib/entry.js"));',
        'assert.equal(require.resolve("pkg-a/sub"), path.join(__dirname, "node_modules/pkg-a/lib/sub.js"));',
        'assert.throws(() => require("pkg-a/import-only"));',
        'assert.throws(() => require("pkg-a/lib/sub.js"));',
        'const child = require("./child");',
        'assert.equal(child.isMain, false);',
        'assert.equal(child.viaModuleRequire, "leaf-ok");',
        'module.exports = "RUNNER_OK";',
      ].join('\n')
    );

    assert.equal(require.main, module);
    assert.equal(require(path.join(tmpDir, 'runner.js')), 'RUNNER_OK');
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }

  // 2. process.nextTick ordering strictly before Promise microtasks
  const order = [];
  await new Promise((resolve) => {
    Promise.resolve().then(() => {
      order.push('promise1');
      process.nextTick(() => order.push('nextTick3'));
    });
    Promise.resolve().then(() => {
      order.push('promise2');
      setTimeout(resolve, 0);
    });
    process.nextTick(() => {
      order.push('nextTick1');
      process.nextTick(() => order.push('nextTick2'));
    });
  });
  assert.deepEqual(order, ['nextTick1', 'nextTick2', 'promise1', 'promise2', 'nextTick3']);

  // 3. TextDecoder encodings, fatal mode, ignoreBOM
  const tdLatin = new TextDecoder('latin1');
  assert.equal(tdLatin.encoding, 'windows-1252');
  assert.equal(tdLatin.decode(new Uint8Array([0x41, 0x80, 0x99, 0xe9])), 'A\u20ac\u2122\xe9');

  const tdUtf16Be = new TextDecoder('utf-16be');
  assert.equal(tdUtf16Be.encoding, 'utf-16be');
  assert.equal(tdUtf16Be.decode(new Uint8Array([0x00, 0x41, 0x00, 0x42])), 'AB');

  const tdUtf16Le = new TextDecoder('utf-16le');
  assert.equal(tdUtf16Le.encoding, 'utf-16le');
  assert.equal(tdUtf16Le.decode(new Uint8Array([0x41, 0x00, 0x42, 0x00])), 'AB');

  const tdFatal = new TextDecoder('utf-8', { fatal: true });
  assert.throws(
    () => tdFatal.decode(new Uint8Array([0xff, 0xfe])),
    (e) => e instanceof TypeError && e.code === 'ERR_ENCODING_INVALID_ENCODED_DATA'
  );
  assert.throws(
    () => new TextDecoder('bogus-encoding'),
    (e) => e instanceof RangeError && e.code === 'ERR_ENCODING_NOT_SUPPORTED'
  );
  assert.equal(new TextDecoder('utf-8').decode(new Uint8Array([0xef, 0xbb, 0xbf, 0x61])), 'a');
  assert.equal(new TextDecoder('utf-8', { ignoreBOM: true }).decode(new Uint8Array([0xef, 0xbb, 0xbf, 0x61])), '\ufeffa');

  console.log('LOADER_COMPAT_OK');
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
