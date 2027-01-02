import test from 'node:test'
import assert from 'node:assert/strict'
import { timeLimit } from './src/timeLimit.ts'

/** Like fetch: never answers, and rejects as soon as it is cancelled. */
const hang = (signal) =>
  new Promise((_, reject) => {
    const stop = () => reject(new DOMException('cancelled', 'AbortError'))
    if (signal.aborted) stop()
    signal.addEventListener('abort', stop)
  })

test('an answer in time is passed on', async () => {
  let seen
  assert.equal(await timeLimit(async (signal) => ((seen = signal), 7), undefined, 20), 7)
  await new Promise((done) => setTimeout(done, 40))
  assert.equal(seen.aborted, false)
})
test('a request without an answer ends', async () => {
  await assert.rejects(timeLimit(hang, undefined, 10), { name: 'AbortError' })
})
test('the caller can still cancel, before and during the request', async () => {
  const outer = new AbortController()
  const running = timeLimit(hang, outer.signal, 5000)
  outer.abort()
  await assert.rejects(running, { name: 'AbortError' })
  await assert.rejects(timeLimit(hang, outer.signal, 5000), { name: 'AbortError' })
})
