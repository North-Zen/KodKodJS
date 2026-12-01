// KodKodJS Interactive REPL
(function() {
  const ver = (typeof process !== 'undefined' && process.version) ? process.version : '';
  console.log(`KodKodJS ${ver} (SpiderMonkey ESR 153)`);
  console.log('Type ".exit" or press Ctrl+C / Ctrl+D to exit\n');

  const util = require('node:util');

  while (true) {
    print('kod> ');

    const line = typeof __kod_read_line === 'function' ? __kod_read_line() : null;
    if (line === null) {
      console.log();
      break;
    }

    const trimmed = line.trim();
    if (!trimmed) continue;
    if (trimmed === '.exit') break;

    let evalCode = trimmed;
    if (evalCode.startsWith('const ') || evalCode.startsWith('let ')) {
      evalCode = 'var ' + evalCode.slice(evalCode.indexOf(' ') + 1);
    }

    try {
      let res;
      try {
        res = (0, eval)('(' + evalCode + ')');
      } catch (_) {
        res = (0, eval)(evalCode);
      }
      if (res !== undefined) {
        console.log(util.inspect(res, { colors: true, depth: 2 }));
      }
    } catch (err) {
      console.error(err ? (err.stack || err.message || err) : err);
    }
  }
})();
