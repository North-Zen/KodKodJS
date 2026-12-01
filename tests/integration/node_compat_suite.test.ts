import { describe, it } from 'node:test';
import assert from 'node:assert';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { EventEmitter } from 'node:events';
import stream, { PassThrough, Transform, pipeline } from 'node:stream';
import { promisify } from 'node:util';
import zlib from 'node:zlib';
import { URL, URLSearchParams, fileURLToPath, pathToFileURL } from 'node:url';
import { Buffer } from 'node:buffer';
import dns from 'node:dns';
import net from 'node:net';

const pipelineAsync = promisify(pipeline);

describe('Node.js & Bun Edge-Case Compatibility Suite', () => {
  it('node:fs promises writeFile/readFile/mkdir/rm recursive', async () => {
    const tmpRoot = path.join(os.tmpdir(), `kod_compat_fs_${Date.now()}_${Math.random().toString(36).slice(2)}`);
    const nestedDir = path.join(tmpRoot, 'a', 'b', 'c');
    const filePath = path.join(nestedDir, 'hello.txt');

    await fs.promises.mkdir(nestedDir, { recursive: true });
    await fs.promises.writeFile(filePath, 'KodKodJS-Compat-FS', 'utf8');
    const content = await fs.promises.readFile(filePath, 'utf8');
    assert.strictEqual(content, 'KodKodJS-Compat-FS');

    const buf = await fs.promises.readFile(filePath);
    assert.ok(Buffer.isBuffer(buf));
    assert.strictEqual(buf.toString('utf8'), 'KodKodJS-Compat-FS');

    await fs.promises.rm(tmpRoot, { recursive: true, force: true });
    assert.strictEqual(fs.existsSync(tmpRoot), false);
  });

  it('node:path join, resolve, relative, parse, format, posix', () => {
    assert.strictEqual(path.posix.join('/foo', 'bar', 'baz/asdf', 'quux', '..'), '/foo/bar/baz/asdf');
    assert.strictEqual(path.posix.resolve('/foo/bar', './baz'), '/foo/bar/baz');
    assert.strictEqual(path.posix.resolve('/foo/bar', '/tmp/file/'), '/tmp/file');
    assert.strictEqual(path.posix.relative('/data/orandea/test/aaa', '/data/orandea/impl/bbb'), '../../impl/bbb');

    const parsed = path.posix.parse('/home/user/dir/file.txt');
    assert.deepStrictEqual(parsed, {
      root: '/',
      dir: '/home/user/dir',
      base: 'file.txt',
      ext: '.txt',
      name: 'file',
    });
    assert.strictEqual(path.posix.format(parsed), '/home/user/dir/file.txt');
    assert.strictEqual(path.join('a', 'b', '..', 'c'), path.join('a', 'c'));
  });

  it('node:events once, prependListener, removeAllListeners, setMaxListeners', async () => {
    const ee = new EventEmitter();
    ee.setMaxListeners(20);
    assert.strictEqual(ee.getMaxListeners(), 20);

    const order: string[] = [];
    ee.on('tick', (v: string) => order.push(`on:${v}`));
    ee.prependListener('tick', (v: string) => order.push(`prepend:${v}`));
    ee.emit('tick', '1');
    assert.deepStrictEqual(order, ['prepend:1', 'on:1']);

    const oncePromise = new Promise<unknown[]>((resolve) => {
      ee.once('ready', (...args: unknown[]) => resolve(args));
    });
    setTimeout(() => ee.emit('ready', 'ok', 42), 5);
    const args = await oncePromise;
    assert.deepStrictEqual(args, ['ok', 42]);

    ee.removeAllListeners('tick');
    assert.strictEqual(ee.listenerCount('tick'), 0);
  });

  it('node:stream PassThrough, Transform, pipeline (callback & promise) + node:zlib gzipSync/gunzipSync', async () => {
    // zlib sync roundtrip
    const raw = Buffer.from('Hello zlib compression in KodKodJS! '.repeat(4), 'utf8');
    const gz = zlib.gzipSync(raw);
    assert.ok(gz.length < raw.length);
    const unzipped = zlib.gunzipSync(gz);
    assert.strictEqual(unzipped.toString('utf8'), raw.toString('utf8'));

    // PassThrough + Transform + pipeline (callback)
    const pt1 = new PassThrough();
    const upper = new Transform({
      transform(chunk: Buffer, _enc: string, cb: (err?: Error | null, data?: Buffer) => void) {
        cb(null, Buffer.from(chunk.toString('utf8').toUpperCase(), 'utf8'));
      },
    });
    const out1: Buffer[] = [];
    const sink1 = new PassThrough();
    sink1.on('data', (c: Buffer) => out1.push(c));

    await new Promise<void>((resolve, reject) => {
      pipeline(pt1, upper, sink1, (err?: Error | null) => {
        if (err) reject(err);
        else resolve();
      });
      pt1.write('hello ');
      pt1.end('world');
    });
    assert.strictEqual(Buffer.concat(out1).toString('utf8'), 'HELLO WORLD');

    // pipeline promise (stream.promises or promisify)
    const pt2 = new PassThrough();
    const reverse = new Transform({
      transform(chunk: Buffer, _enc: string, cb: (err?: Error | null, data?: Buffer) => void) {
        cb(null, Buffer.from(chunk.toString('utf8').split('').reverse().join(''), 'utf8'));
      },
    });
    const out2: Buffer[] = [];
    const sink2 = new PassThrough();
    sink2.on('data', (c: Buffer) => out2.push(c));

    const p = stream.promises?.pipeline
      ? stream.promises.pipeline(pt2, reverse, sink2)
      : pipelineAsync(pt2, reverse, sink2);
    pt2.end('abc');
    await p;
    assert.strictEqual(Buffer.concat(out2).toString('utf8'), 'cba');
  });

  it('node:url URL, URLSearchParams, fileURLToPath, pathToFileURL', () => {
    const u = new URL('https://example.com:8443/foo/bar?a=1&b=two#hash');
    assert.strictEqual(u.protocol, 'https:');
    assert.strictEqual(u.hostname, 'example.com');
    assert.strictEqual(u.port, '8443');
    assert.strictEqual(u.pathname, '/foo/bar');
    assert.strictEqual(u.hash, '#hash');
    assert.strictEqual(u.searchParams.get('a'), '1');
    assert.strictEqual(u.searchParams.get('b'), 'two');

    const params = new URLSearchParams('x=1&y=2&x=3');
    assert.deepStrictEqual(params.getAll('x'), ['1', '3']);
    params.set('y', 'updated');
    assert.strictEqual(params.toString(), 'x=1&y=updated&x=3');

    const fileUrl = pathToFileURL('/tmp/kodkod test/file.ts');
    assert.ok(fileUrl.href.startsWith('file:///tmp/kodkod%20test/file.ts'));
    assert.strictEqual(fileURLToPath(fileUrl), '/tmp/kodkod test/file.ts');
  });

  it('node:buffer Buffer.concat, Buffer.byteLength, hex, base64, slice/subarray', () => {
    const b1 = Buffer.from('hello ', 'utf8');
    const b2 = Buffer.from('world', 'utf8');
    const joined = Buffer.concat([b1, b2]);
    assert.strictEqual(joined.toString('utf8'), 'hello world');
    assert.strictEqual(Buffer.byteLength('€', 'utf8'), 3);

    const hex = joined.toString('hex');
    assert.strictEqual(Buffer.from(hex, 'hex').toString('utf8'), 'hello world');

    const b64 = joined.toString('base64');
    assert.strictEqual(Buffer.from(b64, 'base64').toString('utf8'), 'hello world');

    const sub = joined.subarray(0, 5);
    const slc = joined.slice(6, 11);
    assert.strictEqual(sub.toString('utf8'), 'hello');
    assert.strictEqual(slc.toString('utf8'), 'world');
  });

  it('node:dns promises.lookup + node:net createServer/connect echo', async () => {
    const lookupRes = await dns.promises.lookup('127.0.0.1');
    assert.strictEqual(lookupRes.address, '127.0.0.1');
    assert.strictEqual(lookupRes.family, 4);

    const echoed = await new Promise<string>((resolve, reject) => {
      const port = 14099;
      const server = net.createServer((socket) => {
        socket.on('data', (chunk: Buffer) => {
          socket.write(chunk);
        });
      });
      server.on('error', reject);
      server.listen(port, '127.0.0.1', () => {
        const client = net.connect(port, '127.0.0.1', () => {
          client.write('ping-echo');
        });
        client.on('error', reject);
        client.on('data', (data: Buffer) => {
          const text = data.toString('utf8');
          client.end();
          server.close(() => resolve(text));
        });
      });
    });
    assert.strictEqual(echoed, 'ping-echo');
  });
});
