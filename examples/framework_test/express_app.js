// Real-world Express.js on KodKodJS
const express = require('express');

const app = express();
const PORT = Number(process.env.PORT) || 3011;

app.use(express.json());

app.use((req, res, next) => {
  req.intercepted = true;
  next();
});

app.get('/', (req, res) => {
  res.json({ message: 'Hello from Express on KodKodJS!' });
});

app.get('/api/users/:id', (req, res) => {
  res.json({
    id: req.params.id,
    query: req.query,
    intercepted: req.intercepted
  });
});

app.post('/api/echo', (req, res) => {
  res.json({
    received: req.body,
    intercepted: req.intercepted
  });
});

app.listen(PORT, '127.0.0.1', () => {
  console.log(`Express listening on http://127.0.0.1:${PORT}`);
});
