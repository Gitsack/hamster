import test from 'node:test'
import assert from 'node:assert/strict'
import { airsToday } from './src/releaseDay.ts'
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

test('an episode due today has no airtime, so it airs today unless it is here', () => {
  const row = (episodeNumber, extra) => ({ seasonNumber: 1, episodeNumber, daysUntil: 0, ...extra })
  const rows = [
    row(1),
    row(2, { requested: true }),
    row(3, { available: true }),
    row(4, { downloading: true }),
    row(5, { daysUntil: 1 }),
    row(6, { daysUntil: -1 }),
    row(7, { daysUntil: null }),
  ]
  assert.deepEqual(
    rows.filter(airsToday).map((r) => r.episodeNumber),
    [1, 2]
  )
  const [season] = seasonsOf(rows)
  // Requesting a season still covers everything that is not here or requested yet.
  assert.deepEqual([season.airing, season.upcoming, season.remaining], [2, 1, 4])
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
