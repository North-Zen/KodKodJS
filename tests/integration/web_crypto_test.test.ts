import { describe, it, expect } from 'kod:test';
import crypto from 'node:crypto';
import http from 'node:http';
import { ReadableStream as WebReadableStream, TransformStream as WebTransformStream } from 'node:stream/web';
import { WebSocketServer } from 'kod:ws';

describe('Milestone 2: WinterTC / Web APIs + node:crypto + WebSocket', () => {
  it('AbortController & AbortSignal (abort, timeout, any, event)', async () => {
    const ac = new AbortController();
    expect(ac.signal.aborted).toBe(false);

    let eventFired = false;
    ac.signal.addEventListener('abort', () => {
      eventFired = true;
    });
    ac.abort('cancelled');
    expect(ac.signal.aborted).toBe(true);
    expect(ac.signal.reason).toBe('cancelled');
    expect(eventFired).toBe(true);

    const staticAborted = AbortSignal.abort('done');
    expect(staticAborted.aborted).toBe(true);
    expect(staticAborted.reason).toBe('done');

    const ac1 = new AbortController();
    const ac2 = new AbortController();
    const combined = AbortSignal.any([ac1.signal, ac2.signal]);
    expect(combined.aborted).toBe(false);
    ac2.abort('second');
    expect(combined.aborted).toBe(true);
    expect(combined.reason).toBe('second');

    const timed = AbortSignal.timeout(20);
    expect(timed.aborted).toBe(false);
    await new Promise((r) => setTimeout(r, 45));
    expect(timed.aborted).toBe(true);
  });

  it('Blob & File (text, arrayBuffer, slice, stream)', async () => {
    const blob = new Blob(['Hello, ', 'KodKodJS!'], { type: 'text/plain' });
    expect(blob.size).toBe(16);
    expect(blob.type).toBe('text/plain');
    expect(await blob.text()).toBe('Hello, KodKodJS!');

    const ab = await blob.arrayBuffer();
    expect(ab.byteLength).toBe(16);

    const sliced = blob.slice(7, 15, 'text/plain');
    expect(await sliced.text()).toBe('KodKodJS');

    const reader = blob.stream().getReader();
    const first = await reader.read();
    expect(first.done).toBe(false);
    expect(new TextDecoder().decode(first.value)).toBe('Hello, KodKodJS!');
    const end = await reader.read();
    expect(end.done).toBe(true);

    const file = new File(['abc'], 'hello.txt', { type: 'text/plain', lastModified: 12345 });
    expect(file.name).toBe('hello.txt');
    expect(file.lastModified).toBe(12345);
    expect(await file.text()).toBe('abc');
  });

  it('FormData (append, set, get, getAll, has, delete, iterators)', () => {
    const fd = new FormData();
    fd.append('tag', 'a');
    fd.append('tag', 'b');
    expect(fd.has('tag')).toBe(true);
    expect(fd.get('tag')).toBe('a');
    expect(fd.getAll('tag')).toEqual(['a', 'b']);

    fd.set('tag', 'c');
    expect(fd.getAll('tag')).toEqual(['c']);

    fd.append('name', 'kod');
    const entries = [...fd];
    expect(entries).toEqual([['tag', 'c'], ['name', 'kod']]);
    expect([...fd.keys()]).toEqual(['tag', 'name']);
    expect([...fd.values()]).toEqual(['c', 'kod']);

    fd.delete('tag');
    expect(fd.has('tag')).toBe(false);
    expect(fd.get('tag')).toBe(null);
  });

  it('Headers, Request, Response & fetch integration', async () => {
    const h = new Headers({ 'Content-Type': 'application/json' });
    h.append('X-Test', '1');
    h.append('X-Test', '2');
    expect(h.get('content-type')).toBe('application/json');
    expect(h.get('x-test')).toBe('1, 2');

    const resp = Response.json({ ok: true, count: 42 }, { status: 201 });
    expect(resp.status).toBe(201);
    expect(resp.ok).toBe(true);
    const cloned = resp.clone();
    expect(await resp.json()).toEqual({ ok: true, count: 42 });
    expect(await cloned.text()).toBe('{"ok":true,"count":42}');

    const server = http.createServer((req, res) => {
      let body = '';
      req.on('data', (c) => { body += c.toString(); });
      req.on('end', () => {
        res.writeHead(200, { 'Content-Type': 'application/json', 'X-Echo': req.headers['x-custom'] || '' });
        res.end(JSON.stringify({ method: req.method, body }));
      });
    });

    const port = 19876;
    await new Promise<void>((resolve) => server.listen(port, '127.0.0.1', resolve));

    try {
      const req = new Request(`http://127.0.0.1:${port}/test`, {
        method: 'POST',
        headers: { 'X-Custom': 'wintertc' },
        body: 'hello-fetch'
      });
      const res = await fetch(req);
      expect(res.status).toBe(200);
      expect(res.headers.get('x-echo')).toBe('wintertc');
      const data = await res.json();
      expect(data).toEqual({ method: 'POST', body: 'hello-fetch' });

      // AbortSignal cancellation
      const ac = new AbortController();
      ac.abort('stop-now');
      let abortedErr: unknown = null;
      try {
        await fetch(`http://127.0.0.1:${port}/test`, { signal: ac.signal });
      } catch (e) {
        abortedErr = e;
      }
      expect(abortedErr).toBe('stop-now');
    } finally {
      await new Promise<void>((resolve) => server.close(resolve));
    }
  });

  it('WHATWG Streams (ReadableStream, WritableStream, TransformStream, node:stream/web)', async () => {
    expect(ReadableStream).toBe(WebReadableStream);
    expect(TransformStream).toBe(WebTransformStream);

    const qs = new CountQueuingStrategy({ highWaterMark: 2 });
    expect(qs.size()).toBe(1);
    const bqs = new ByteLengthQueuingStrategy({ highWaterMark: 16 });
    expect(bqs.size(new Uint8Array(5))).toBe(5);

    const readable = new ReadableStream({
      start(controller) {
        controller.enqueue('hello');
        controller.enqueue('world');
        controller.close();
      }
    });

    const upper = new TransformStream({
      transform(chunk, controller) {
        controller.enqueue(String(chunk).toUpperCase());
      }
    });

    const collected: string[] = [];
    const writable = new WritableStream({
      write(chunk) {
        collected.push(chunk);
      }
    });

    await readable.pipeThrough(upper).pipeTo(writable);
    expect(collected).toEqual(['HELLO', 'WORLD']);
  });

  it('node:crypto (HMAC, PBKDF2, timingSafeEqual, AES-256-GCM, AES-256-CBC) & globalThis.crypto', () => {
    const hmac = crypto.createHmac('sha256', 'secret-key').update('hello').digest('hex');
    expect(hmac.length).toBe(64);
    expect(hmac).toBe(crypto.createHmac('sha256', 'secret-key').update('hello').digest('hex'));

    const dk = crypto.pbkdf2Sync('password', 'salt', 1000, 32, 'sha256');
    expect(dk.length).toBe(32);

    const a = Buffer.from('123456');
    const b = Buffer.from('123456');
    const c = Buffer.from('123457');
    expect(crypto.timingSafeEqual(a, b)).toBe(true);
    expect(crypto.timingSafeEqual(a, c)).toBe(false);

    // AES-256-GCM
    const key = crypto.randomBytes(32);
    const iv = crypto.randomBytes(12);
    const cipher = crypto.createCipheriv('aes-256-gcm', key, iv);
    cipher.setAAD(Buffer.from('aad-data'));
    const enc = Buffer.concat([cipher.update('Secret Payload', 'utf8'), cipher.final()]);
    const tag = cipher.getAuthTag();

    const decipher = crypto.createDecipheriv('aes-256-gcm', key, iv);
    decipher.setAAD(Buffer.from('aad-data'));
    decipher.setAuthTag(tag);
    const dec = Buffer.concat([decipher.update(enc), decipher.final()]).toString('utf8');
    expect(dec).toBe('Secret Payload');

    // AES-256-CBC
    const ivCbc = crypto.randomBytes(16);
    const cbcEnc = crypto.createCipheriv('aes-256-cbc', key, ivCbc);
    const ctCbc = Buffer.concat([cbcEnc.update('CBC Message', 'utf8'), cbcEnc.final()]);
    const cbcDec = crypto.createDecipheriv('aes-256-cbc', key, ivCbc);
    const ptCbc = Buffer.concat([cbcDec.update(ctCbc), cbcDec.final()]).toString('utf8');
    expect(ptCbc).toBe('CBC Message');

    // WebCrypto baseline
    const arr = new Uint8Array(16);
    globalThis.crypto.getRandomValues(arr);
    expect(arr.some((x) => x !== 0)).toBe(true);
    const uuid = globalThis.crypto.randomUUID();
    expect(uuid.length).toBe(36);
  });

  it('WebSocket client <-> WebSocketServer roundtrip (text + binary)', async () => {
    const wss = new WebSocketServer({ port: 0, host: '127.0.0.1' });
    await new Promise<void>((resolve) => wss.on('listening', resolve));
    const port = wss.address().port;

    wss.on('connection', (serverWs) => {
      serverWs.addEventListener('message', (ev) => {
        if (typeof ev.data === 'string') {
          serverWs.send(`echo:${ev.data}`);
        } else {
          serverWs.send(ev.data);
        }
      });
    });

    try {
      const received: Array<string | ArrayBuffer> = [];
      await new Promise<void>((resolve, reject) => {
        const ws = new WebSocket(`ws://127.0.0.1:${port}`);
        ws.binaryType = 'arraybuffer';
        ws.onopen = () => {
          ws.send('ping');
          ws.send(new Uint8Array([1, 2, 3, 4]));
        };
        ws.onmessage = (ev) => {
          received.push(ev.data);
          if (received.length === 2) {
            ws.close(1000, 'done');
          }
        };
        ws.onclose = () => resolve();
        ws.onerror = (err) => reject(new Error(err.message || 'WebSocket error'));
      });

      expect(received[0]).toBe('echo:ping');
      expect(received[1] instanceof ArrayBuffer).toBe(true);
      expect(Array.from(new Uint8Array(received[1] as ArrayBuffer))).toEqual([1, 2, 3, 4]);
    } finally {
      await new Promise<void>((resolve) => wss.close(resolve));
    }
  });
});
