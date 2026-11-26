// Polka Web Framework Test on KodKodJS
const polka = require('polka');

const PORT = Number(process.env.PORT) || 3010;

function logger(req, res, next) {
  req._logged = true;
  next();
}

const app = polka()
  .use(logger)
  .get('/', (req, res) => {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ status: 'ok', engine: 'SpiderMonkey' }));
  })
  .get('/users/:id', (req, res) => {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({
      userId: req.params.id,
      query: req.query || {},
      logged: req._logged,
      handledBy: 'KodKodJS'
    }));
  })
  .listen(PORT, '127.0.0.1', () => {
    console.log(`Polka server listening on http://127.0.0.1:${PORT}`);
  });
