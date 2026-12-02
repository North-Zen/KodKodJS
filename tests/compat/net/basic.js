const assert = require('node:assert/strict');
const dns = require('node:dns');
const net = require('node:net');

async function main() {
  // 1. net.isIP helpers
  assert.equal(net.isIP('127.0.0.1'), 4);
  assert.equal(net.isIPv4('127.0.0.1'), true);
  assert.equal(net.isIP('::1'), 6);
  assert.equal(net.isIPv6('::1'), true);
  assert.equal(net.isIP('not-an-ip'), 0);

  // 2. net.Server ephemeral bind, address(), and binary TCP roundtrip
  const server = net.createServer((sock) => {
    assert.ok(sock.remoteAddress);
    assert.ok(sock.remotePort > 0);
    sock.on('data', (chunk) => {
      sock.write(chunk);
    });
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const addr = server.address();
  assert.ok(addr && addr.port > 0);
  assert.equal(addr.address, '127.0.0.1');
  assert.equal(addr.family, 'IPv4');

  const expected = Buffer.from([0x00, 0x01, 0x7f, 0x80, 0xff, 0x41, 0x42, 0x43]);
  const received = await new Promise((resolve, reject) => {
    const chunks = [];
    const client = net.connect(addr.port, '127.0.0.1', () => {
      client.write(expected);
    });
    client.on('data', (chunk) => {
      chunks.push(chunk);
      const total = Buffer.concat(chunks);
      if (total.length >= expected.length) {
        client.end();
        resolve(total);
      }
    });
    client.on('error', reject);
  });
  assert.deepEqual(received, expected);

  await new Promise((resolve) => server.close(resolve));
  assert.equal(server.address(), null);

  // 3. node:dns lookup & ENOTFOUND handling
  const lookupNumeric = await dns.promises.lookup('127.0.0.1');
  assert.equal(lookupNumeric.address, '127.0.0.1');
  assert.equal(lookupNumeric.family, 4);

  const cbLookup = await new Promise((resolve, reject) => {
    dns.lookup('127.0.0.1', (err, address, family) => {
      if (err) reject(err);
      else resolve({ address, family });
    });
  });
  assert.deepEqual(cbLookup, { address: '127.0.0.1', family: 4 });

  await assert.rejects(
    dns.promises.lookup('nonexistent.kodkod.invalid'),
    (err) => err && (err.code === 'ENOTFOUND' || err.code === 'EAI_AGAIN')
  );

  console.log('NET_DNS_COMPAT_OK');
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
