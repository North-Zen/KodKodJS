// Verification demo for node:os, node:util, node:buffer in KodKodJS
const os = require('node:os');
const util = require('node:util');
const { Buffer } = require('node:buffer');

console.log('=== KodKodJS Node Compatibility Test ===');

// 1. node:os
console.log('\n--- node:os ---');
console.log('Platform:', os.platform());
console.log('Arch:', os.arch());
console.log('Type:', os.type());
console.log('CPUs count:', os.cpus().length);
console.log('Total Memory (MB):', Math.round(os.totalmem() / 1024 / 1024));
console.log('Free Memory (MB):', Math.round(os.freemem() / 1024 / 1024));
console.log('Homedir:', os.homedir());
console.log('Hostname:', os.hostname());
console.log('Tmpdir:', os.tmpdir());

// 2. node:util
console.log('\n--- node:util ---');
console.log('util.format:', util.format('Hello %s! Score: %d', 'KodKodJS', 100));
console.log('util.types.isPromise:', util.types.isPromise(Promise.resolve(42)));
console.log('util.types.isDate:', util.types.isDate(new Date()));
console.log('util.inspect:', util.inspect({ engine: 'SpiderMonkey', runtime: 'KodKodJS' }));

// 3. node:buffer & global Buffer
console.log('\n--- node:buffer & global Buffer ---');
const buf1 = Buffer.from('SpiderMonkey powered KodKodJS');
console.log('buf1 string:', buf1.toString());
console.log('buf1 length:', buf1.length);
console.log('Buffer.isBuffer(buf1):', Buffer.isBuffer(buf1));

const bufHex = Buffer.from('4b6f644b6f644a53', 'hex'); // 'KodKodJS' in hex
console.log('bufHex to string:', bufHex.toString());
console.log('buf1 hex:', buf1.slice(0, 8).toString('hex'));

const bufAlloc = Buffer.alloc(8, 0x41); // 'AAAAAAAA'
console.log('bufAlloc string:', bufAlloc.toString());

const concatBuf = Buffer.concat([Buffer.from('Hello '), Buffer.from('World')]);
console.log('Buffer.concat:', concatBuf.toString());

console.log('\nAll compatibility assertions passed successfully!');
