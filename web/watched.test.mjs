import test from 'node:test'
import assert from 'node:assert/strict'
import { asDetail, asItem } from './src/catalog.ts'
import { seasonsOf } from './src/seasons.ts'
import { lastSeen, markable, seasonMark, unwatched, upcoming, watchStates } from './src/watched.ts'

const row = (seasonNumber, episodeNumber, extra = {}) => ({
  seasonNumber,
  episodeNumber,
  episodeId: seasonNumber + '-' + episodeNumber,
  available: true,
  ...extra,
})

// Each episode is watched a day after the one before it.
const seen = (...ids) =>
  new Map(ids.map((id, n) => [id, `2026-01-0${n + 1}T20:00:00+00:00`]))

test('movie tiles combine the watched mark with the resume position', () => {
  const states = watchStates('movies', { movies: [{ id: 'a' }, { id: 'b' }], shows: [] }, [
    { kind: 'movie', itemId: 'b', start: 30, duration: 120 },
    { kind: 'movie', itemId: 'c', start: 60, duration: 120 },
    { kind: 'movie', itemId: 'd', start: 60, duration: null },
    { kind: 'episode', itemId: 'e', start: 60, duration: 120 },
  ])
  assert.deepEqual(states.get('a'), { watched: true })
  assert.deepEqual(states.get('b'), { watched: true, progress: 0.25, label: '25% played' })
  assert.deepEqual(states.get('c'), { progress: 0.5, label: '50% played' })
  assert.equal(states.size, 3)
})

test('a show is watched once every episode on disk is', () => {
  const shows = [
    { id: 'half', watched: 2, available: 4 },
    { id: 'done', watched: 4, available: 4 },
  ]
  const states = watchStates('tvshows', { movies: [], shows })
  assert.deepEqual(states.get('half'), { progress: 0.5, label: '2 of 4 episodes watched' })
  assert.deepEqual(states.get('done'), { watched: true })
  const show = asItem('tvshows', { id: 'half', episodeCount: 4, downloadedEpisodeCount: 4 })
  assert.equal(unwatched(show, states.get('half')), true)
  assert.equal(unwatched(show, states.get('done')), false)
  assert.equal(unwatched(asItem('movies', { id: 'x', hasFile: false })), false)
})

test('the next air date skips specials, past dates and episodes on disk', () => {
  const later = { available: false, airDate: '2999-01-02' }
  const rows = [
    row(0, 1, { ...later, airDate: '2999-01-01' }),
    row(1, 1, { available: false, airDate: '2020-01-01' }),
    row(1, 2, { airDate: '2999-01-01' }),
    row(1, 4, { ...later, airDate: '2999-01-03' }),
    row(1, 3, later),
  ]
  assert.equal(upcoming(rows).episodeId, '1-3')
  assert.equal(upcoming(rows.slice(0, 3)), undefined)
})

test('a show counts days on the server clock around midnight, in both directions', (t) => {
  // The server is on March 15. The first clock is still on the 14th, the second already on the 16th.
  const clocks = [new Date(2024, 2, 14, 23, 30), new Date(2024, 2, 16, 0, 30)]
  t.mock.timers.enable({ apis: ['Date'] })
  const episodes = [-1, 0, 1, 2].map((daysUntil) => ({
    ...{ id: '1-' + (15 + daysUntil), episodeNumber: 15 + daysUntil, hasFile: false },
    ...{ airDate: '2024-03-' + (15 + daysUntil), daysUntil },
  }))
  const { rows } = asDetail('tvshows', { id: '1', seasons: [{ seasonNumber: 1, episodes }] })
  for (const clock of clocks) {
    t.mock.timers.setTime(clock.getTime())
    assert.equal(upcoming(rows).episodeNumber, 15)
    assert.equal(upcoming(rows.slice(2)).episodeNumber, 16)
    assert.deepEqual(
      markable(rows).map((r) => r.episodeNumber),
      [14]
    )
    const here = rows.map((r) => ({ ...r, available: r.episodeNumber > 14 }))
    assert.equal(markable(here).length, 4)
    assert.equal(seasonsOf(rows)[0].upcoming, 2)
  }
})

test('a season mark tells which episodes it skips and which early marks it clears', () => {
  const rows = [
    row(1, 1),
    row(1, 2, { available: false, daysUntil: -1 }),
    row(1, 3, { available: false, daysUntil: 0 }),
    row(1, 4, { available: false, daysUntil: 1 }),
    row(1, 5, { available: false }),
  ]
  const mark = (list, ...ids) => {
    const { watched, ...groups } = seasonMark(list, (r) => ids.includes(r.episodeNumber))
    const [changes, skipped, early] = [groups.rows, groups.skipped, groups.early].map((group) =>
      group.map((r) => r.episodeNumber)
    )
    return { watched, changes, skipped, early }
  }
  const none = { watched: false, early: [] }
  assert.deepEqual(mark(rows), { ...none, changes: [1, 2], skipped: [3, 4, 5] })
  // An early mark is neither skipped nor cleared while the button still marks.
  assert.deepEqual(mark(rows, 1, 3), { ...none, changes: [1, 2], skipped: [4, 5] })
  assert.deepEqual(mark(rows, 1, 2, 3), {
    watched: true,
    changes: [1, 2, 3],
    skipped: [4, 5],
    early: [3],
  })
  // Nothing to mark, so there is no button. An early mark has its own.
  assert.deepEqual(mark(rows.slice(2)), { ...none, changes: [], skipped: [3, 4, 5] })
  assert.deepEqual(mark(rows.slice(2), 3), { ...none, changes: [], skipped: [4, 5] })
})

test('the place in a show is the regular episode watched last', () => {
  const rows = [row(0, 1), ...[4, 3, 2, 1].flatMap((s) => [row(s, 2), row(s, 1)])]
  const pick = (watched) => lastSeen(rows, watched)?.episodeId
  assert.equal(pick(seen()), undefined)
  assert.equal(pick(seen('0-1')), undefined)
  // The latest date decides, not the furthest episode.
  assert.equal(pick(seen('3-1', '1-1')), '1-1')
  assert.equal(pick(seen('3-1', '0-1')), '3-1')
  // A season marked at once shares one date.
  const at = '2026-01-01T20:00:00+00:00'
  assert.equal(pick(new Map(['2-2', '2-1'].map((id) => [id, at]))), '2-2')
})

test('a season mark leaves out episodes that have not aired', () => {
  const rows = [
    row(1, 1),
    row(1, 2, { available: false, airDate: '2999-01-01' }),
    row(1, 3, { airDate: '2999-01-01' }),
    row(1, 4, { available: false, airDate: '2020-01-01' }),
    { ...row(1, 5), episodeId: undefined },
    row(1, 6, { available: false }),
    row(1, 7, { available: false, airDate: null }),
    row(1, 8),
  ]
  assert.deepEqual(
    markable(rows).map((r) => r.episodeNumber),
    [1, 3, 4, 8]
  )
})
