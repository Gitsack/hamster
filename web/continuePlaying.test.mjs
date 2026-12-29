import test from 'node:test'
import assert from 'node:assert/strict'
import { continueRow, minutes } from './src/continuePlaying.ts'

const day = (n) => `2026-01-${String(n).padStart(2, '0')}T20:00:00+00:00`
const mark = (id, itemId, at, extra = {}) => ({ id, itemId, kind: 'episode', at: day(at), ...extra })
const ids = (...args) => continueRow(...args).map((e) => (e.next ? 'next:' : '') + e.id)

test('an unfinished episode comes before the next one, and each show appears once', () => {
  const positions = [mark('a3', 'a', 5), mark('a1', 'a', 2)]
  const next = [mark('a9', 'a', 4), mark('b2', 'b', 3)]
  assert.deepEqual(ids(positions, next), ['a3', 'next:b2'])
  assert.deepEqual(ids([], next), ['next:a9', 'next:b2'])
})

test('the row is ordered by the latest activity of each title', () => {
  const film = mark('film', 'f', 6, { kind: 'movie' })
  const song = mark('song', null, 1, { kind: 'stream' })
  // Show a was left half way on day 2, but later episodes were watched on day 8.
  const row = ids([film, mark('a1', 'a', 2), song], [mark('a9', 'a', 8), mark('b2', 'b', 4)])
  assert.deepEqual(row, ['a1', 'film', 'next:b2', 'song'])
})

test('a removed show stays out until something newer happens', () => {
  const old = mark('a1', 'a', 2, { hidden: true })
  assert.deepEqual(ids([old]), [])
  assert.deepEqual(ids([old], [mark('a4', 'a', 9)]), ['next:a4'])
  assert.deepEqual(ids([mark('a3', 'a', 9), old]), ['a3'])
})

test('movies and shows never share an entry, and next episodes may still be loading', () => {
  assert.deepEqual(ids([mark('m', 'x', 1, { kind: 'movie' })], [mark('e', 'x', 2)]), ['next:e', 'm'])
  assert.deepEqual(ids([mark('m', 'x', 1)], undefined), ['m'])
})

test('time left is rounded up', () => {
  assert.equal(minutes(3), '1 min')
  assert.equal(minutes(18 * 60 - 20), '18 min')
  assert.equal(minutes(3600), '1 h')
  assert.equal(minutes(3901), '1 h 6 min')
})
