const { EventEmitter } = require('node:events');

const ee = new EventEmitter();
const log = [];

ee.on('ping', (a, b) => log.push(`on:${a}:${b}`));
ee.once('ping', (a) => log.push(`once:${a}`));

ee.emit('ping', 1, 2);
ee.emit('ping', 3, 4);

console.log(log.join(','));
console.log('count:' + ee.listenerCount('ping'));
