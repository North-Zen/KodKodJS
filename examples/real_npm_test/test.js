// Real-world production NPM packages test
const ms = require('ms');
const mime = require('mime-types');
const minimist = require('minimist');

console.log('=== Production NPM Package Interop Verification ===\n');

// 1. ms (Time format parsing)
console.log('1. Testing "ms":');
console.log('   ms("2 days") =', ms('2 days'));
console.log('   ms("2.5 hrs") =', ms('2.5 hrs'));
console.log('   ms(60000) =', ms(60000));
if (ms('2 days') !== 172800000) throw new Error('ms failed');

// 2. mime-types (MIME lookups & content-type parsing)
console.log('\n2. Testing "mime-types":');
console.log('   mime.lookup("json") =', mime.lookup('json'));
console.log('   mime.lookup(".html") =', mime.lookup('.html'));
console.log('   mime.contentType("markdown") =', mime.contentType('markdown'));
console.log('   mime.extension("application/json") =', mime.extension('application/json'));
if (mime.lookup('json') !== 'application/json') throw new Error('mime lookup failed');

// 3. minimist (CLI argument parser)
console.log('\n3. Testing "minimist":');
const parsed = minimist(['--foo', 'bar', '-a', '123', 'extraArg']);
console.log('   minimist result:', JSON.stringify(parsed));
if (parsed.foo !== 'bar' || parsed.a !== 123 || parsed._[0] !== 'extraArg') {
  throw new Error('minimist parse failed');
}

console.log('\nAll production NPM packages verified and working unmodified!');
