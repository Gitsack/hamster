import test from 'node:test'
import assert from 'node:assert/strict'
import { noticeKey, noticeText, playText } from './src/notices.ts'
import { keyBytes, obstacle } from './src/push.ts'

const tv = (...seasons) => ({
  answer: 'first',
  mediaType: 'tv',
  play: null,
  seasons: seasons.map(([season, present, total, complete = false]) => ({
    season,
    present,
    total,
    complete,
  })),
})

test('a season is only called complete when the server says so', () => {
  assert.equal(noticeText(tv([2, 3, 10])), 'Season 2 · 3 of 10 episodes ready')
  assert.equal(noticeText(tv([2, 1, 1])), 'Season 2 · 1 episode ready')
  assert.equal(noticeText(tv([2, 10, 10])), 'Season 2 · 10 episodes ready')
  assert.equal(noticeText(tv([2, 10, 10, true])), 'Season 2 complete · 10 episodes')
  assert.equal(noticeText(tv([0, 2, 5])), 'Specials · 2 of 5 episodes ready')
})
test('a whole show fits in one line', () => {
  const full = [1, 2, 3, 5].map((n) => [n, 8, 8, true])
  assert.equal(noticeText(tv(...full)), 'Seasons 1–3 and 5 complete')
  assert.equal(
    noticeText(tv([1, 8, 8, true], [2, 1, 8])),
    'Season 1 complete · 8 episodes · Season 2 · 1 of 8 episodes ready'
  )
  assert.equal(
    noticeText(tv([0, 1, 8], [1, 1, 8], [2, 1, 8])),
    'Episodes ready in Seasons 1 and 2 and Specials'
  )
})
test('other answers name what to do next', () => {
  const text = (mediaType, answer = 'ready', play = null) =>
    noticeText({ mediaType, answer, play, seasons: [] })
  assert.equal(text('movie'), 'Ready to watch')
  assert.equal(text('album'), 'Ready to listen')
  assert.equal(text('book'), 'Ready to read')
  assert.equal(text('book', 'ready', { kind: 'audiobook', files: [] }), 'Ready to listen')
  assert.equal(text('movie', 'declined'), 'Your request was declined')
})
test('buttons say what they start', () => {
  assert.deepEqual(playText({ kind: 'episode', season: 2, episode: 4, files: [] }, 'Harbor'), [
    'Play S2 E4',
    'Play Harbor season 2 episode 4',
  ])
  assert.deepEqual(playText({ kind: 'book', readable: true, files: [] }, 'Tide')[0], 'Read')
  assert.deepEqual(playText({ kind: 'book', readable: false, files: [] }, 'Tide')[0], 'Download')
})
test('more episodes make a new notice of the same title', () => {
  const notice = (n) => ({ id: 'a', requests: [{ askedAt: '1', marks: { 'first:1': n } }] })
  assert.equal(noticeKey(notice(1)), noticeKey(notice(1)))
  assert.notEqual(noticeKey(notice(1)), noticeKey(notice(2)))
})
test('push explains what stands in the way', () => {
  const ready = {
    isSecureContext: true,
    serviceWorker: true,
    pushManager: true,
    notification: 'default',
    ios: false,
    standalone: false,
  }
  assert.equal(obstacle(ready), undefined)
  assert.equal(obstacle({ ...ready, notification: 'granted' }), undefined)
  assert.equal(obstacle({ ...ready, notification: 'denied' }), 'blocked')
  assert.equal(obstacle({ ...ready, isSecureContext: false }), 'insecure')
  const missing = { ...ready, pushManager: false, notification: undefined }
  assert.equal(obstacle(missing), 'unsupported')
  assert.equal(obstacle({ ...missing, ios: true }), 'home-screen')
  assert.equal(obstacle({ ...missing, ios: true, standalone: true }), 'unsupported')
})
test('server keys use the URL alphabet', () => {
  assert.deepEqual([...keyBytes('_-8')], [255, 239])
})
