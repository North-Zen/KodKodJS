import { Hono } from 'hono';
import { Database } from 'bun:sqlite';
import http from 'node:http';

interface ItemRow {
  id: number;
  name: string;
  price: number;
}

const db = new Database(':memory:');
db.run('CREATE TABLE items (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, price INTEGER NOT NULL)');
db.run("INSERT INTO items (name, price) VALUES ('Wand', 100), ('Potion', 50)");

const app = new Hono();

app.use('*', async (c, next) => {
  await next();
  c.header('X-Powered-By', 'KodKodJS-Hono');
});

app.get('/', (c) => {
  return c.json({ message: 'Hello from Hono + TypeScript + SQLite on KodKodJS!' });
});

app.post('/items', async (c) => {
  const body = await c.req.json<{ name: string; price: number }>();
  const row = db
    .query('INSERT INTO items (name, price) VALUES (?, ?) RETURNING id, name, price')
    .get(body.name, body.price) as ItemRow;
  return c.json({ created: row }, 201);
});

app.get('/items/:id', (c) => {
  const id = Number(c.req.param('id'));
  const row = db
    .query('SELECT id, name, price FROM items WHERE id = ?')
    .get(id) as ItemRow | null;
  if (!row) {
    return c.json({ error: 'Not found' }, 404);
  }
  return c.json({ item: row });
});

const PORT = Number(process.env.PORT) || 3013;

const server = http.createServer((req, res) => {
  const chunks: Buffer[] = [];
  req.on('data', (chunk: Buffer) => {
    chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk));
  });
  req.on('end', async () => {
    try {
      const fullUrl = `http://127.0.0.1:${PORT}${req.url || '/'}`;
      const bodyBuf = chunks.length > 0 ? Buffer.concat(chunks) : undefined;
      const method = req.method || 'GET';
      const hasBody = method !== 'GET' && method !== 'HEAD' && bodyBuf && bodyBuf.length > 0;
      const request = new Request(fullUrl, {
        method,
        headers: req.headers as Record<string, string>,
        body: hasBody ? bodyBuf : undefined,
      });
      const response = await app.fetch(request);
      const outHeaders: Record<string, string> = {};
      response.headers.forEach((value: string, key: string) => {
        outHeaders[key] = value;
      });
      res.writeHead(response.status, outHeaders);
      const text = await response.text();
      res.end(text);
    } catch (err: any) {
      res.writeHead(500, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ error: err?.message || String(err) }));
    }
  });
});

server.listen(PORT, '127.0.0.1', () => {
  console.log(`Hono listening on http://127.0.0.1:${PORT}`);
});
