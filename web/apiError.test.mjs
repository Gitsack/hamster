import test from 'node:test'
import assert from 'node:assert/strict'
import { apiError, canRetry, ConnectionError, loadAdvice } from './src/apiError.ts'

test('provider errors keep the provider and the retry hint', () => {
  const busy = apiError(503, {
    error: 'MusicBrainz is busy right now. Try again in a moment.',
    provider: 'MusicBrainz',
    retryable: true,
  })
  assert.equal(busy.message, 'MusicBrainz is busy right now. Try again in a moment.')
  assert.equal(busy.provider, 'MusicBrainz')
  assert.equal(busy.status, 503)
  assert.ok(canRetry(busy))

  const key = apiError(502, {
    error: 'TMDB rejected the API key. Check it in Settings → Media → Libraries.',
    provider: 'TMDB',
    retryable: false,
  })
  assert.equal(canRetry(key), false)
})

test('other API errors keep their message and are not retried', () => {
  assert.equal(
    apiError(409, { error: { message: 'Already requested.' } }).message,
    'Already requested.'
  )
  const empty = apiError(500, null)
  assert.equal(empty.message, 'Request failed (500).')
  assert.equal(canRetry(empty), false)
  assert.equal(canRetry(new Error('offline')), false)
  assert.equal(apiError(503, { error: 'x', retryable: 'yes' }).retryable, false)
})

test('a list that did not load blames the connection only when nothing answered', () => {
  const lost = new ConnectionError()
  assert.equal(loadAdvice(lost), lost.message)
  assert.match(lost.message, /not answering.*server is running/)
  const network = /not answering|connection|device|reach/i
  for (const status of [400, 403, 404, 429, 500, 502, 503])
    assert.doesNotMatch(loadAdvice(apiError(status, null)), network, String(status))
  assert.match(loadAdvice(apiError(403, null)), /permission/)
  assert.doesNotMatch(loadAdvice(apiError(500, null)), /permission/)
  // A broken body or a bug in reading it is not a lost connection either.
  assert.doesNotMatch(loadAdvice(new TypeError('rows.map is not a function')), network)
})
