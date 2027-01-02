// A push service on this computer, with browsers that keep their own keys. It checks and
// decrypts every message with code Hamster does not use: http_ece and node:crypto.
import assert from 'node:assert/strict'
import { createECDH, createPublicKey, randomBytes, verify } from 'node:crypto'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { setTimeout as sleep } from 'node:timers/promises'
import * as ece from 'http_ece'

export async function startPushService() {
  const devices = new Map()
  const server = createServer(async (req, res) => {
    const chunks = []
    for await (const chunk of req) chunks.push(chunk)
    const device = devices.get(new URL(req.url, 'http://localhost').pathname)
    if (!device || device.gone) return res.writeHead(410).end()
    device.requests.push({ headers: req.headers, body: Buffer.concat(chunks) })
    res.writeHead(device.busy-- > 0 ? 503 : 201).end()
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  server.unref()
  const origin = 'http://127.0.0.1:' + server.address().port

  function browser(name) {
    const pair = createECDH('prime256v1')
    const p256dh = pair.generateKeys('base64url')
    const auth = randomBytes(16).toString('base64url')
    const endpoint = origin + '/' + name
    const device = { requests: [], busy: 0, gone: false }
    devices.set('/' + name, device)
    function read({ headers, body }, key) {
      assert.equal(headers['content-encoding'], 'aes128gcm')
      assert.ok(Number(headers.ttl) > 0)
      const [, token, sender] = headers.authorization.match(/^vapid t=(\S+), k=(\S+)$/)
      assert.equal(sender, key, 'Signed with the key the browser subscribed to')
      const point = Buffer.from(key, 'base64url')
      const publicKey = createPublicKey({
        format: 'jwk',
        key: {
          kty: 'EC',
          crv: 'P-256',
          x: point.subarray(1, 33).toString('base64url'),
          y: point.subarray(33).toString('base64url'),
        },
      })
      const [head, claims, signature] = token.split('.')
      assert.ok(
        verify(
          'sha256',
          Buffer.from(head + '.' + claims),
          { key: publicKey, dsaEncoding: 'ieee-p1363' },
          Buffer.from(signature, 'base64url')
        )
      )
      const { aud, exp, sub } = JSON.parse(Buffer.from(claims, 'base64url'))
      assert.equal(aud, origin)
      assert.ok(exp > Date.now() / 1000 && exp <= Date.now() / 1000 + 86400)
      assert.equal(sub, 'mailto:push@example.test')
      const plain = ece.decrypt(body, { version: 'aes128gcm', privateKey: pair, authSecret: auth })
      return JSON.parse(plain)
    }
    return {
      device,
      subscription: { endpoint, p256dh, auth },
      /** Waits for the next messages and leaves none behind. */
      async take(count, key) {
        for (let i = 0; i < 150 && device.requests.length < count; i++) await sleep(100)
        const seen = device.requests.splice(0)
        assert.equal(seen.length, count, name + ' got ' + seen.length + ' messages')
        assert.equal(new Set(seen.map((r) => r.body.length)).size, count ? 1 : 0)
        return seen.map((request) => read(request, key))
      },
    }
  }
  return { origin, browser }
}
