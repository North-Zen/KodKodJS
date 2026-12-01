import { describe, it, expect } from 'kod:test';
import { Worker, isMainThread, threadId, MessageChannel } from 'node:worker_threads';
import { Database as BunDatabase } from 'bun:sqlite';
import { DatabaseSync } from 'node:sqlite';
import { performance, PerformanceObserver } from 'node:perf_hooks';
import vm from 'node:vm';
import readline from 'node:readline';
import readlinePromises from 'node:readline/promises';
import { PassThrough } from 'node:stream';

describe('Milestone 3: worker_threads, sqlite, perf_hooks, vm, readline', () => {
  it('node:worker_threads bidirectional postMessage + workerData + exit', async () => {
    expect(isMainThread).toBe(true);
    expect(threadId).toBe(0);

    const workerCode = `
      const { isMainThread, threadId, workerData, parentPort } = require('node:worker_threads');
      if (isMainThread) throw new Error('expected worker thread');
      if (threadId <= 0) throw new Error('expected positive threadId');
      parentPort.on('message', (msg) => {
        if (msg.cmd === 'multiply') {
          parentPort.postMessage({ result: msg.value * workerData.factor, tid: threadId });
          parentPort.close();
        }
      });
    `;

    const result = await new Promise<{ result: number; tid: number; code: number }>((resolve, reject) => {
      const worker = new Worker(workerCode, {
        eval: true,
        workerData: { factor: 6 },
      });
      let msgResult: { result: number; tid: number } | null = null;
      worker.on('message', (msg: { result: number; tid: number }) => {
        msgResult = msg;
      });
      worker.on('error', reject);
      worker.on('exit', (code: number) => {
        if (!msgResult) {
          reject(new Error('Worker exited without sending message'));
        } else {
          resolve({ result: msgResult.result, tid: msgResult.tid, code });
        }
      });
      worker.postMessage({ cmd: 'multiply', value: 7 });
    });

    expect(result.result).toBe(42);
    expect(result.tid > 0).toBe(true);
    expect(result.code).toBe(0);
  });

  it('node:worker_threads MessageChannel / MessagePort', async () => {
    const { port1, port2 } = new MessageChannel();
    const received = await new Promise<string>((resolve) => {
      port2.on('message', (msg: { greeting: string }) => {
        port1.close();
        port2.close();
        resolve(msg.greeting);
      });
      port1.postMessage({ greeting: 'hello-channel' });
    });
    expect(received).toBe('hello-channel');
  });

  it('bun:sqlite & node:sqlite :memory: CRUD and parameterized queries', () => {
    const db = new BunDatabase(':memory:');
    db.exec('CREATE TABLE users (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, score REAL NOT NULL);');

    const insert = db.prepare('INSERT INTO users (name, score) VALUES (?, ?)');
    const r1 = insert.run('Alice', 95.5);
    const r2 = insert.run('Bob', 88.0);
    expect(r1.changes).toBe(1);
    expect(r1.lastInsertRowid).toBe(1);
    expect(r2.lastInsertRowid).toBe(2);

    const alice = db.query('SELECT id, name, score FROM users WHERE name = ?').get('Alice');
    expect(alice.name).toBe('Alice');
    expect(alice.score).toBe(95.5);

    const highScorers = db.prepare('SELECT name FROM users WHERE score >= ? ORDER BY id ASC').all(85);
    expect(highScorers.length).toBe(2);
    expect(highScorers[0].name).toBe('Alice');
    expect(highScorers[1].name).toBe('Bob');

    const upd = db.prepare('UPDATE users SET score = ? WHERE name = ?').run(99.0, 'Bob');
    expect(upd.changes).toBe(1);
    expect(db.prepare('SELECT score FROM users WHERE name = ?').get('Bob').score).toBe(99.0);

    db.prepare('DELETE FROM users WHERE name = ?').run('Alice');
    expect(db.prepare('SELECT COUNT(*) AS cnt FROM users').get().cnt).toBe(1);
    db.close();

    // Verify node:sqlite alias works too
    const db2 = new DatabaseSync(':memory:');
    db2.exec('CREATE TABLE kv (k TEXT, v INT);');
    db2.prepare('INSERT INTO kv VALUES (?, ?)').run('answer', 42);
    expect(db2.prepare('SELECT v FROM kv WHERE k = ?').get('answer').v).toBe(42);
    db2.close();
  });

  it('node:perf_hooks mark, measure, and PerformanceObserver', async () => {
    performance.clearMarks();
    performance.clearMeasures();

    const observed: string[] = [];
    const obs = new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) {
        observed.push(entry.name);
      }
    });
    obs.observe({ entryTypes: ['measure'] });

    expect(typeof performance.timeOrigin).toBe('number');
    const t0 = performance.now();
    performance.mark('m3-start');
    await new Promise((r) => setTimeout(r, 15));
    performance.mark('m3-end');
    const m = performance.measure('m3-work', 'm3-start', 'm3-end');
    const t1 = performance.now();

    expect(t1 >= t0).toBe(true);
    expect(m.entryType).toBe('measure');
    expect(m.duration >= 0).toBe(true);
    expect(performance.getEntriesByName('m3-work', 'measure').length).toBe(1);

    await new Promise((r) => setTimeout(r, 5));
    expect(observed.includes('m3-work')).toBe(true);
    obs.disconnect();
    performance.clearMarks();
    performance.clearMeasures();
  });

  it('node:vm Script, createContext, isContext, runInThisContext, runInNewContext', () => {
    expect(vm.runInThisContext('6 * 7')).toBe(42);

    const sandbox: Record<string, unknown> = { a: 10, b: 32 };
    expect(vm.isContext(sandbox)).toBe(false);
    vm.createContext(sandbox);
    expect(vm.isContext(sandbox)).toBe(true);

    const sum = vm.runInNewContext('total = a + b; total', sandbox);
    expect(sum).toBe(42);
    expect(sandbox.total).toBe(42);

    const script = new vm.Script('x * 2 + 2');
    expect(script.runInNewContext({ x: 20 })).toBe(42);
  });

  it('node:readline & node:readline/promises line events and question', async () => {
    const input = new PassThrough();
    const rl = readline.createInterface({ input });

    const lines: string[] = [];
    let closed = false;
    rl.on('line', (line: string) => lines.push(line));
    rl.on('close', () => {
      closed = true;
    });

    const qPromise = new Promise<string>((resolve) => {
      rl.question('Name? ', (ans: string) => resolve(ans));
    });
    input.write('KodKod\nfirst line\nsecond line\n');
    input.end();

    const answer = await qPromise;
    expect(answer).toBe('KodKod');
    expect(lines.length).toBe(2);
    expect(lines[0]).toBe('first line');
    expect(lines[1]).toBe('second line');
    expect(closed).toBe(true);

    const input2 = new PassThrough();
    const rl2 = readlinePromises.createInterface({ input: input2 });
    const q2 = rl2.question('Ping? ');
    input2.write('Pong\n');
    expect(await q2).toBe('Pong');
    rl2.close();
  });
});
