import test from 'node:test'
import assert from 'node:assert/strict'
import { key, monthGrid, calendarMatches, episodeName, releaseStatus } from './src/calendarDates.ts'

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
test('an episode is split from its show at the last episode number', () => {
  const name = (title, mediaType = 'episode') => episodeName({ title, mediaType })
  assert.deepEqual(name('Harbor - North - S01E02 - Low Tide - Part 2'), {
    show: 'Harbor - North',
    episode: 'S01E02 · Low Tide - Part 2',
  })
  assert.deepEqual(name('Harbor - S12E104 - '), { show: 'Harbor', episode: 'S12E104' })
  assert.equal(name('Harbor'), undefined)
  assert.equal(name('Harbor - S01E02 - Low Tide', 'movie'), undefined)
})
