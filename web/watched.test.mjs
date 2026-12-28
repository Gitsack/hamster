import test from 'node:test'
import assert from 'node:assert/strict'
import { asItem } from './src/catalog.ts'
import { markable, nextUp, unwatched, watchStates } from './src/watched.ts'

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

test('next up follows the viewer once they have started, and air dates before that', () => {
  const rows = [
    row(0, 1),
    row(1, 1),
    row(1, 2, { available: false }),
    row(1, 3),
    row(2, 1, { available: false, airDate: '2999-01-01' }),
  ]
  const pick = (...ids) => {
    const next = nextUp(rows, seen(...ids))
    return next && [next.row.episodeId, next.ready]
  }
  assert.deepEqual(pick(), ['2-1', false])
  assert.deepEqual(pick('1-1'), ['1-3', true])
  assert.deepEqual(pick('1-1', '1-3'), ['2-1', false])
  assert.equal(nextUp(rows).ready, false)
  assert.equal(nextUp(rows.slice(0, 2), seen()).row.episodeId, '1-1')
  assert.ok(!nextUp(rows.slice(0, 2), seen('1-1')))
})

test('next up continues after the episode watched last', () => {
  const rows = [4, 3, 2, 1].flatMap((s) => [row(s, 2), row(s, 1)])
  const pick = (watched) => nextUp(rows, watched)?.row.episodeId
  // Seasons 1 and 2 were seen before Hamster kept track.
  assert.equal(pick(seen('3-1')), '3-2')
  assert.equal(pick(seen('3-1', '3-2')), '4-1')
  // The latest date decides, not the furthest episode.
  assert.equal(pick(seen('3-1', '1-1')), '1-2')
  assert.equal(pick(seen('3-1', '3-2', '2-2')), '4-1')
  // A season marked at once shares one date.
  const at = '2026-01-01T20:00:00+00:00'
  assert.equal(pick(new Map(['2-2', '2-1'].map((id) => [id, at]))), '3-1')
  // Nothing follows the finale, and a special does not start the show.
  assert.equal(pick(seen('4-2')), undefined)
  assert.equal(nextUp([row(0, 1), ...rows], seen('0-1')).row.episodeId, '1-1')
  assert.equal(pick(seen()), '1-1')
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
