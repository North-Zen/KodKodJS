// Gate P3 Compat: NPM Package resolution & JSON require smoke test
const path = require('node:path');

console.log('=== KodKodJS NPM Resolution Smoke Test ===');

// 1. Direct JSON require
const pkg = require('./test_modules/node_modules/my-awesome-package/package.json');
console.log('1. JSON file required successfully:');
console.log('   Package name:   ', pkg.name);
console.log('   Package version:', pkg.version);

// 2. Bare specifier package resolution walking up node_modules
const testDir = path.join(__dirname, 'test_modules');
const localRequire = globalThis.createRequire(testDir);

console.log('\n2. Resolving bare specifier require("my-awesome-package"):');
const myModule = localRequire('my-awesome-package');
console.log('   Module info:', myModule.info);
console.log('   Module calculate(15, 6) =', myModule.calculate(15, 6)); // (15 + 6) * 2 = 42

if (myModule.calculate(15, 6) === 42) {
  console.log('\nAll NPM resolution smoke tests passed successfully!');
} else {
  throw new Error('Calculation mismatch in required package!');
}
