import { describe, it } from 'node:test';
import assert from 'node:assert';
import dgram from 'node:dgram';

describe('node:dgram & crypto.subtle', () => {
  it('performs UDP roundtrip with dgram.createSocket("udp4")', async () => {
    await new Promise<void>((resolve, reject) => {
      const server = dgram.createSocket('udp4');
      const client = dgram.createSocket('udp4');

      server.on('error', reject);
      client.on('error', reject);

      server.on('message', (msg: Buffer, rinfo: { address: string; port: number; family: string; size: number }) => {
        try {
          assert.strictEqual(msg.toString('utf8'), 'hello-udp');
          assert.ok(rinfo.port > 0);
          assert.strictEqual(rinfo.family, 'IPv4');
          client.close(() => {
            server.close(() => resolve());
          });
        } catch (err) {
          reject(err);
        }
      });

      server.bind(0, '127.0.0.1', () => {
        const addr = server.address();
        assert.strictEqual(addr.address, '127.0.0.1');
        assert.ok(addr.port > 0);
        client.send('hello-udp', addr.port, '127.0.0.1');
      });
    });
  });

  it('computes SHA-256 digest via crypto.subtle.digest', async () => {
    const data = new TextEncoder().encode('hello');
    const hashBuf = await crypto.subtle.digest('SHA-256', data);
    assert.ok(hashBuf instanceof ArrayBuffer);
    const hex = Buffer.from(hashBuf).toString('hex');
    assert.strictEqual(
      hex,
      '2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824'
    );
  });

  it('signs and verifies HMAC-SHA256 via crypto.subtle', async () => {
    const rawKey = new TextEncoder().encode('super-secret-hmac-key');
    const key = await crypto.subtle.importKey(
      'raw',
      rawKey,
      { name: 'HMAC', hash: 'SHA-256' },
      false,
      ['sign', 'verify']
    );
    const msg = new TextEncoder().encode('authenticate me');
    const sig = await crypto.subtle.sign('HMAC', key, msg);
    assert.ok(sig instanceof ArrayBuffer);
    const valid = await crypto.subtle.verify('HMAC', key, sig, msg);
    assert.strictEqual(valid, true);

    const tampered = new TextEncoder().encode('tampered');
    const invalid = await crypto.subtle.verify('HMAC', key, sig, tampered);
    assert.strictEqual(invalid, false);
  });

  it('encrypts and decrypts AES-256-GCM via crypto.subtle', async () => {
    const rawKey = crypto.getRandomValues(new Uint8Array(32));
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const aad = new TextEncoder().encode('header');
    const plaintext = new TextEncoder().encode('Secret WebCrypto payload!');

    const key = await crypto.subtle.importKey(
      'raw',
      rawKey,
      { name: 'AES-GCM' },
      false,
      ['encrypt', 'decrypt']
    );

    const ciphertext = await crypto.subtle.encrypt(
      { name: 'AES-GCM', iv, additionalData: aad },
      key,
      plaintext
    );
    assert.ok(ciphertext instanceof ArrayBuffer);
    assert.strictEqual(ciphertext.byteLength, plaintext.byteLength + 16);

    const decrypted = await crypto.subtle.decrypt(
      { name: 'AES-GCM', iv, additionalData: aad },
      key,
      ciphertext
    );
    assert.strictEqual(new TextDecoder().decode(decrypted), 'Secret WebCrypto payload!');
  });
});
