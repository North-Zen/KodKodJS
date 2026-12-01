const crypto = require('node:crypto');

const h = crypto.createHash('sha256').update('hello kodkod').digest('hex');
const mac = crypto.createHmac('sha256', 'secret-key').update('payload').digest('hex');

console.log(h);
console.log(mac);
console.log(crypto.timingSafeEqual(Buffer.from('abc'), Buffer.from('abc')));
console.log(crypto.timingSafeEqual(Buffer.from('abc'), Buffer.from('abd')));
