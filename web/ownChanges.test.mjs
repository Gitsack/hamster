import test from 'node:test'
import assert from 'node:assert/strict'
import { ownChanges } from './src/ownChanges.ts'
import { ApiError } from './src/apiError.ts'

const sam = { id: 'sam', email: 'sam@example.test', fullName: 'Sam', isAdmin: false, session: 's1' }
const kim = { id: 'kim', email: 'kim@example.test', fullName: 'Kim', isAdmin: false, session: 'k1' }

/** A server with one cookie for all tabs. It acts only for the session that a request names. */
function shared(user) {
  const server = { user, saved: [], checks: 0, replaced: [] }
  server.send = async (path, body, signal, method = 'GET', session) => {
    if (path === 'me') {
      server.checks++
      if (server.broken) throw server.broken
      return server.user
    }
    server.before?.()
    if (session && session !== server.user.session) throw new ApiError('Request failed (412).', 412)
    if (method !== 'GET') server.saved.push([server.user.id, path])
    return server.user.id
  }
  server.page = ownChanges(server.send, user, (by) => server.replaced.push(by.id))
  return server
}

test('a change is saved for the account that the page shows', async () => {
  const server = shared(sam)
  await server.page('user/profile', {}, undefined, 'PUT')
  await server.page('for-you/feedback', {})
  assert.deepEqual(server.saved, [['sam', 'user/profile'], ['sam', 'for-you/feedback']])
  assert.equal(server.checks, 0)
})

test('a change is never sent again for another account', async () => {
  const server = shared(sam)
  server.user = kim
  for (const method of ['PUT', 'POST', 'DELETE'])
    await assert.rejects(server.page('watchlist/movie/1', {}, undefined, method), {
      message: 'Not saved. This browser is now signed in as Kim, not Sam.',
    })
  assert.deepEqual(server.saved, [])
  assert.deepEqual(server.replaced, ['kim', 'kim', 'kim'])
  // Reads go on as before.
  assert.equal(await server.page('movies'), 'kim')
})

test('the same account goes on with its new session, once per change', async () => {
  const server = shared(sam)
  server.user = { ...sam, session: 's2' }
  await Promise.all([server.page('a', {}), server.page('b', {})])
  await server.page('c', {})
  assert.deepEqual(server.saved.map(([, path]) => path).sort(), ['a', 'b', 'c'])
  assert.equal(server.checks, 1)
  assert.deepEqual(server.replaced, [])
})

test('someone who signs in between the check and the second try gets nothing', async () => {
  const server = shared(sam)
  server.user = { ...sam, session: 's2' }
  let tries = 0
  server.before = () => {
    if (++tries === 2) server.user = kim
  }
  await assert.rejects(server.page('a', {}), /now signed in as Kim/)
  assert.deepEqual(server.saved, [])
})

test('without an answer about who is signed in nothing is sent again', async () => {
  const server = shared(sam)
  server.user = { ...sam, session: 's2' }
  for (const broken of [new TypeError('Failed to fetch'), new ApiError('Request failed (503).', 503)]) {
    server.broken = broken
    await assert.rejects(server.page('a', {}), /couldn’t check who is signed in\. Try again/)
  }
  server.broken = new Error('Your session expired. Sign in again.')
  await assert.rejects(server.page('a', {}), server.broken)
  assert.deepEqual(server.saved, [])
  server.broken = undefined
  await server.page('a', {})
  assert.deepEqual(server.saved, [['sam', 'a']])
})

test('refused automatic saves do not interrupt', async () => {
  const server = shared(sam)
  server.user = kim
  await assert.rejects(server.page('user/resume', {}, undefined, 'PUT'))
  assert.deepEqual(server.replaced, [])
  await assert.rejects(server.page('user/resume', { start: 0, hide: false }, undefined, 'PUT'))
  assert.deepEqual(server.replaced, ['kim'], 'Taking a title off the dashboard is not automatic')
})

test('a server without session names works as before', async () => {
  const server = shared({ ...sam, session: undefined })
  await server.page('a', {})
  assert.deepEqual(server.saved, [['sam', 'a']])
})
