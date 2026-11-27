import { describe, it, expect } from 'kod:test';
import cluster from 'node:cluster';
import http2 from 'node:http2';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

describe('Milestone 5: node:cluster & node:http2', () => {
  it('node:cluster isPrimary, setupPrimary, fork, online, and exit', async () => {
    expect(cluster.isPrimary).toBe(true);
    expect(cluster.isMaster).toBe(true);
    expect(cluster.isWorker).toBe(false);

    const tmpWorker = path.join(os.tmpdir(), `kod_cluster_worker_${Date.now()}.js`);
    fs.writeFileSync(
      tmpWorker,
      `const cluster = require('node:cluster');
       const assert = require('node:assert');
       assert.strictEqual(cluster.isPrimary, false);
       assert.strictEqual(cluster.isWorker, true);
       assert.strictEqual(cluster.worker.id, 1);`
    );

    cluster.setupPrimary({ exec: tmpWorker });

    let sawOnline = false;
    const exitCode = await new Promise<number | null>((resolve, reject) => {
      const worker = cluster.fork({ CUSTOM_VAR: 'hello' });
      worker.on('online', () => {
        sawOnline = true;
      });
      worker.on('exit', (code) => {
        resolve(code);
      });
      worker.on('error', reject);
    });

    try {
      fs.unlinkSync(tmpWorker);
    } catch (_) {}

    expect(sawOnline).toBe(true);
    expect(exitCode).toBe(0);
  });

  it('node:http2 createServer + connect request/response', async () => {
    expect(http2.constants.HTTP2_HEADER_STATUS).toBe(':status');
    expect(http2.constants.HTTP_STATUS_OK).toBe(200);

    const server = http2.createServer((req, res) => {
      let body = '';
      req.on('data', (chunk) => {
        body += chunk.toString();
      });
      req.on('end', () => {
        res.writeHead(200, { 'content-type': 'application/json' });
        res.end(JSON.stringify({
          method: req.method,
          url: req.url,
          httpVersion: req.httpVersion,
          echo: body,
        }));
      });
    });

    const port = 18923;
    await new Promise<void>((resolve) => {
      server.listen(port, '127.0.0.1', () => resolve());
    });

    const client = http2.connect(`http://127.0.0.1:${port}`);
    const result = await new Promise<{ status: number; body: string }>((resolve, reject) => {
      const stream = client.request({
        ':method': 'POST',
        ':path': '/h2-echo',
        'content-type': 'text/plain',
      });
      let status = 0;
      let respBody = '';
      stream.on('response', (headers) => {
        status = Number(headers[':status']);
      });
      stream.setEncoding('utf8');
      stream.on('data', (chunk) => {
        respBody += chunk;
      });
      stream.on('end', () => {
        resolve({ status, body: respBody });
      });
      stream.on('error', reject);
      stream.end('ping-http2');
    });

    client.close();
    await new Promise<void>((resolve) => server.close(() => resolve()));

    expect(result.status).toBe(200);
    const parsed = JSON.parse(result.body);
    expect(parsed.method).toBe('POST');
    expect(parsed.url).toBe('/h2-echo');
    expect(parsed.httpVersion).toBe('2.0');
    expect(parsed.echo).toBe('ping-http2');
  });

  it('node:http2 multiplexed concurrent streams on single session', async () => {
    const server = http2.createServer((req, res) => {
      const delayMs = req.url === '/slow' ? 40 : 5;
      setTimeout(() => {
        res.writeHead(200, { 'content-type': 'application/json' });
        res.end(JSON.stringify({ path: req.url, httpVersion: req.httpVersion }));
      }, delayMs);
    });

    const port = 18924;
    await new Promise<void>((resolve) => {
      server.listen(port, '127.0.0.1', () => resolve());
    });

    const client = http2.connect(`http://127.0.0.1:${port}`);
    const paths = ['/slow', '/fast-1', '/fast-2', '/fast-3', '/fast-4'];

    const results = await Promise.all(
      paths.map(
        (p) =>
          new Promise<{ path: string; status: number; body: any }>((resolve, reject) => {
            const stream = client.request({ ':method': 'GET', ':path': p });
            let status = 0;
            let body = '';
            stream.on('response', (headers) => {
              status = Number(headers[':status']);
            });
            stream.setEncoding('utf8');
            stream.on('data', (chunk) => {
              body += chunk;
            });
            stream.on('end', () => {
              resolve({ path: p, status, body: JSON.parse(body) });
            });
            stream.on('error', reject);
            stream.end();
          })
      )
    );

    await new Promise<void>((resolve) => client.close(() => resolve()));
    await new Promise<void>((resolve) => server.close(() => resolve()));

    expect(results.length).toBe(5);
    for (let i = 0; i < paths.length; i++) {
      expect(results[i].status).toBe(200);
      expect(results[i].body.path).toBe(paths[i]);
      expect(results[i].body.httpVersion).toBe('2.0');
    }
  });
});
