import test from 'node:test'
import assert from 'node:assert/strict'
import { apiError, canRetry } from './src/apiError.ts'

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
