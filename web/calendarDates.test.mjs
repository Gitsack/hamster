import test from 'node:test'
import assert from 'node:assert/strict'
import { key, monthGrid, calendarMatches, outToday, releaseStatus } from './src/calendarDates.ts'

test('calendar grid contains complete local weeks across leap years and year boundaries', () => {
  const leap = monthGrid(new Date(2024, 1, 29))
  assert.equal(leap.end, '2024-02-29')
  assert.equal(key(leap.days[0]), '2024-01-29')
  assert.equal(key(leap.days.at(-1)), '2024-03-03')
  assert.equal(monthGrid(new Date(2021, 1, 1)).days.length, 28)
  const year = monthGrid(new Date(2024, 11, 1))
  assert.equal(year.days.length, 42)
  assert.equal(key(year.days.at(-1)), '2025-01-05')
})
test('calendar filters keep adjacent days browsable but count only current month releases', () => {
  const movie = { mediaType: 'movie', hasFile: false, startDate: '2024-03-22' }
  const items = [
    movie,
    { ...movie, hasFile: true },
    { ...movie, mediaType: 'episode' },
    { ...movie, startDate: '2024-02-29' },
    { ...movie, startDate: '2024-03-01' },
  ]
  const match = (kind, status) => calendarMatches(items, kind, status, '2024-03-01', '2024-03-31')
  assert.equal(match('', 'all').count, 4)
  assert.equal(match('movie', 'owned').count, 1)
  const missing = match('movie', 'missing')
  assert.equal(missing.count, 2)
  assert.equal(missing.byDay.get('2024-02-29').length, 1)
  assert.deepEqual(missing.dates, ['2024-03-01', '2024-03-22'])
  assert.deepEqual(match('episode', 'owned').dates, [])
})
test('calendar status separates overdue requests from upcoming and unrequested releases', () => {
  const status = (startDate, state = {}) =>
    releaseStatus({ startDate, hasFile: false, ...state }, '2024-03-15')
  assert.equal(status('2024-03-14', { requested: true }), 'missing')
  assert.equal(status('2024-03-14'), 'unrequested')
  assert.equal(status('2024-03-15', { requested: true }), 'upcoming')
  assert.equal(status('2024-04-01'), 'upcoming')
  assert.equal(status('2024-04-01', { hasFile: true }), 'owned')
  assert.equal(status('2024-03-14', { hasFile: true, downloading: true }), 'downloading')
})
test('films follow the server, and one released today says so', () => {
  const film = (more) => ({
    mediaType: 'movie',
    startDate: '2024-03-15',
    hasFile: false,
    upcoming: false,
    ...more,
  })
  const status = (more) => releaseStatus(film(more), '2024-03-15')
  const out = (more) => outToday(film(more), '2024-03-15')
  assert.equal(status({ requested: true }), 'missing')
  assert.equal(status({}), 'unrequested')
  assert.ok(out({ requested: true }) && out({}))
  assert.equal(status({ startDate: '2024-03-16', upcoming: true }), 'upcoming')
  assert.equal(status({ startDate: '2024-03-16', hasFile: true }), 'owned')
  // Files, transfers, other days and other media keep their plain status.
  for (const more of [
    { hasFile: true },
    { downloading: true },
    { startDate: '2024-03-14' },
    { upcoming: true },
    { mediaType: 'album', upcoming: null },
  ])
    assert.equal(out(more), false)
  assert.equal(status({ mediaType: 'album', upcoming: null }), 'upcoming')
})
