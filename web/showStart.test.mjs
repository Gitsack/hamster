import test from 'node:test'
import assert from 'node:assert/strict'
import { continueRow } from './src/continuePlaying.ts'
import { showEntry, showStart } from './src/showStart.ts'

const day = (n) => `2026-01-${String(n).padStart(2, '0')}T20:00:00+00:00`
const entry = (id, itemId, at, extra = {}) => ({ id, itemId, kind: 'episode', at: day(at), ...extra })
const row = (seasonNumber, episodeNumber, onDisk = true) => ({
  seasonNumber,
  episodeNumber,
  episodeId: seasonNumber + '-' + episodeNumber,
  available: onDisk,
  media: onDisk ? { src: 'x', kind: 'video' } : undefined,
})
// Each episode is watched a day after the one before it.
const seen = (...ids) => new Map(ids.map((id, n) => [id, day(n + 1)]))
const start = (rows, watched, positions = [], next = []) => {
  const s = showStart('a', rows, watched, positions, next)
  return s && [s.state, s.entry?.id ?? s.row.episodeId]
}

test('a show offers exactly the entry the dashboard has for it', () => {
  const film = entry('film', 'a', 9, { kind: 'movie' })
  const cases = [
    [[entry('a3', 'a', 5), entry('a1', 'a', 2)], [entry('a9', 'a', 4), entry('b2', 'b', 3)]],
    [[], [entry('b2', 'b', 5), entry('a9', 'a', 4)]],
    [[film, entry('b1', 'b', 8)], [entry('a9', 'a', 4)]],
    // Removed with an old position, then watched again: the position stays out.
    [[entry('a1', 'a', 2, { hidden: true })], [entry('a4', 'a', 9)]],
    [[entry('a3', 'a', 9), entry('a1', 'a', 2, { hidden: true })], []],
  ]
  for (const [positions, next] of cases)
    for (const show of ['a', 'b']) {
      const card = continueRow(positions, next).find(
        (e) => e.kind === 'episode' && e.itemId === show
      )
      assert.deepEqual(showEntry(show, positions, next), card)
    }
})

test('a show removed from the dashboard keeps its place in details', () => {
  const position = entry('a3', 'a', 5, { hidden: true })
  const next = entry('a4', 'a', 4, { hidden: true })
  assert.deepEqual(continueRow([position], [next]), [])
  assert.equal(showEntry('a', [position], [next]).id, 'a3')
  assert.deepEqual([showEntry('a', [], [next])].map((e) => [e.id, e.next]), [['a4', true]])
})

test('an unfinished episode is resumed and a next one started', () => {
  const rows = [row(1, 1), row(1, 2)]
  const next = [entry('a2', 'a', 4)]
  assert.deepEqual(start(rows, seen('1-1'), [entry('a1', 'a', 2)], next), ['resume', 'a1'])
  assert.deepEqual(start(rows, seen('1-1'), [], next), ['next', 'a2'])
})

test('a new show starts at its first regular episode with a file', () => {
  assert.deepEqual(start([row(0, 1), row(1, 1), row(1, 2)], seen()), ['new', '1-1'])
  assert.deepEqual(start([row(0, 1), row(1, 1, false), row(1, 2)], seen()), ['new', '1-2'])
  // A special does not start the show.
  assert.deepEqual(start([row(0, 1), row(1, 1)], seen('0-1')), ['new', '1-1'])
  assert.deepEqual(start([row(0, 1), row(1, 1, false)], seen()), ['new', '0-1'])
  assert.equal(start([row(1, 1, false)], seen()), undefined)
})

test('a show with nothing next says why', () => {
  const done = (rows, ...ids) => {
    const s = showStart('a', rows, seen(...ids), [], [])
    return [s.state, s.row.episodeId, s.again, s.all, s.more, s.last?.episodeId]
  }
  const rows = [row(1, 1), row(1, 2)]
  assert.deepEqual(done(rows, '1-1', '1-2'), ['done', '1-1', true, true, false, '1-2'])
  // The next episode has no file yet.
  const waiting = [...rows, row(1, 3, false)]
  assert.deepEqual(done(waiting, '1-1', '1-2'), ['done', '1-1', true, true, true, '1-2'])
  // A gap before the last episode seen is not called a next episode.
  assert.deepEqual(done(rows, '1-2'), ['done', '1-1', false, false, false, '1-2'])
})
