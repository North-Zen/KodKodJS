const assert = require('node:assert');
const fs = require('node:fs');
const fsp = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');

(async () => {
  const tmpRoot = path.join(os.tmpdir(), `kod_compat_fs_${process.pid}`);
  fs.rmSync(tmpRoot, { recursive: true, force: true });
  fs.mkdirSync(tmpRoot, { recursive: true });

  // 1) Binary sync + async roundtrip (no hex corruption of arbitrary bytes)
  const binPath = path.join(tmpRoot, 'bin.dat');
  const expectedBytes = Buffer.from([0x00, 0x01, 0x7f, 0x80, 0xfe, 0xff, 0x41, 0x42]);
  fs.writeFileSync(binPath, expectedBytes);
  const readSyncBuf = fs.readFileSync(binPath);
  assert.ok(Buffer.isBuffer(readSyncBuf));
  assert.deepStrictEqual(Array.from(readSyncBuf), Array.from(expectedBytes));

  const readAsyncBuf = await fsp.readFile(binPath);
  assert.ok(Buffer.isBuffer(readAsyncBuf));
  assert.deepStrictEqual(Array.from(readAsyncBuf), Array.from(expectedBytes));

  // 2) appendFile, readdir, stat, rename, unlink via fs & node:fs/promises
  const logPath = path.join(tmpRoot, 'app.log');
  await fsp.writeFile(logPath, 'line1\n');
  await fsp.appendFile(logPath, 'line2\n');
  assert.strictEqual(await fsp.readFile(logPath, 'utf8'), 'line1\nline2\n');

  const entries = (await fsp.readdir(tmpRoot)).slice().sort();
  assert.deepStrictEqual(entries, ['app.log', 'bin.dat']);

  const dirents = fs.readdirSync(tmpRoot, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name));
  assert.strictEqual(dirents[0].name, 'app.log');
  assert.strictEqual(dirents[0].isFile(), true);
  assert.strictEqual(dirents[0].isDirectory(), false);

  const renamedPath = path.join(tmpRoot, 'app.renamed.log');
  await fsp.rename(logPath, renamedPath);
  assert.strictEqual(fs.existsSync(logPath), false);
  const st = await fsp.stat(renamedPath);
  assert.strictEqual(st.isFile(), true);
  assert.strictEqual(st.size, 12);

  await fsp.unlink(renamedPath);
  assert.strictEqual(fs.existsSync(renamedPath), false);

  // 3) FD sync + async FileHandle operations
  const fdPath = path.join(tmpRoot, 'fd.dat');
  const fd = fs.openSync(fdPath, 'w+');
  assert.strictEqual(fs.writeSync(fd, Buffer.from('abcdef'), 0, 6, 0), 6);
  const outBuf = Buffer.alloc(4);
  assert.strictEqual(fs.readSync(fd, outBuf, 0, 4, 2), 4);
  assert.strictEqual(outBuf.toString('utf8'), 'cdef');
  assert.strictEqual(fs.fstatSync(fd).size, 6);
  fs.closeSync(fd);

  const handle = await fsp.open(fdPath, 'r+');
  const hBuf = Buffer.alloc(3);
  const { bytesRead } = await handle.read(hBuf, 0, 3, 1);
  assert.strictEqual(bytesRead, 3);
  assert.strictEqual(hBuf.toString('utf8'), 'bcd');
  await handle.close();

  // 4) Streaming createWriteStream + createReadStream with multiple small chunks
  const streamPath = path.join(tmpRoot, 'stream.bin');
  const totalBytes = 4096 * 3;
  const srcChunkA = Buffer.alloc(4096, 0x31);
  const srcChunkB = Buffer.alloc(4096, 0x32);
  const srcChunkC = Buffer.alloc(4096, 0x33);

  await new Promise((resolve, reject) => {
    const ws = fs.createWriteStream(streamPath);
    ws.on('error', reject);
    ws.on('finish', resolve);
    ws.write(srcChunkA);
    ws.write(srcChunkB);
    ws.end(srcChunkC);
  });

  const chunks = [];
  await new Promise((resolve, reject) => {
    const rs = fs.createReadStream(streamPath, { highWaterMark: 4096 });
    rs.on('error', reject);
    rs.on('data', (chunk) => chunks.push(chunk));
    rs.on('end', resolve);
  });
  const streamResult = Buffer.concat(chunks);
  assert.strictEqual(streamResult.length, totalBytes);
  assert.strictEqual(streamResult[0], 0x31);
  assert.strictEqual(streamResult[4096], 0x32);
  assert.strictEqual(streamResult[8192], 0x33);

  await fsp.rm(tmpRoot, { recursive: true, force: true });
  console.log('fs_compat_ok');
})();
