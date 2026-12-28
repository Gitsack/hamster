import test from 'node:test'
import assert from 'node:assert/strict'
import { seasonsOf } from './src/seasons.ts'

test('season coverage counts each episode once and includes unrequested upcoming episodes', () => {
  const [season] = seasonsOf(
    [
      { available: true, requested: true, downloading: true },
      { available: true },
      { downloading: true, requested: true },
      { downloading: true },
      { requested: true, airDate: '2999-02-01' },
      { airDate: '2999-01-01' },
      {},
    ].map((row, i) => ({ ...row, seasonNumber: 2, episodeNumber: i + 1 }))
  )
  assert.equal(season.total, 7)
  assert.equal(season.owned, 2)
  assert.equal(season.active, 2)
  assert.equal(season.pending, 1)
  assert.equal(season.upcoming, 1)
  assert.equal(season.remaining, 2)
  assert.equal(season.requested, true)
})

test('sorts sparse seasons numerically with specials last and keeps removal available for owned requests', () => {
  const seasons = seasonsOf([
    { seasonNumber: 0 },
    { seasonNumber: 10, available: true, requested: true },
    { seasonNumber: 2, available: true },
    { seasonNumber: 3, downloading: true },
  ])
  assert.deepEqual(
    seasons.map((s) => s.name),
    ['Season 2', 'Season 3', 'Season 10', 'Specials']
  )
  assert.deepEqual(
    seasons.map((s) => s.remaining),
    [0, 0, 0, 1]
  )
  assert.deepEqual(
    seasons.map((s) => s.requested),
    [false, false, true, false]
  )
  assert.deepEqual(seasonsOf([]), [])
})
