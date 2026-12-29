import test from 'node:test'
import assert from 'node:assert/strict'

// West of Greenwich, where reading a calendar day as UTC shows the day before.
process.env.TZ = 'America/Los_Angeles'
const { formatDate } = await import('./src/formatDate.ts')
const { countdown, releaseLabel } = await import('./src/releaseDay.ts')
const { asDetail } = await import('./src/catalog.ts')
const { enumLabel } = await import('./src/labels.ts')

const day = { day: 'numeric', month: 'short', year: 'numeric' }
const short = (...parts) => new Date(...parts).toLocaleDateString(undefined, day)

test('a calendar day never shifts with the time zone or gains a time', () => {
  assert.equal(formatDate('2021-03-02'), short(2021, 2, 2))
  assert.equal(formatDate('2021-03-02', 'long'), short(2021, 2, 2))
  assert.equal(formatDate('2021-03-02', 'relative'), short(2021, 2, 2))
})

test('timestamps use local time, and only the long style shows it', () => {
  // 03:05 UTC is still the previous evening here.
  const stamp = '2021-03-02T03:05:00Z'
  assert.equal(formatDate(stamp), short(2021, 2, 1))
  const long = formatDate(stamp, 'long')
  assert.ok(long.startsWith(short(2021, 2, 1)), long)
  assert.match(long, /0?7.05/)
})

test('relative times count up for a week, then become a date', () => {
  const ago = (minutes) => new Date(Date.now() - minutes * 60000)
  const relative = (minutes) => formatDate(ago(minutes).toISOString(), 'relative')
  assert.equal(relative(0), 'just now')
  assert.equal(relative(5.5), '5m ago')
  assert.equal(relative(125), '2h ago')
  assert.equal(relative(3 * 1440 + 5), '3d ago')
  assert.equal(relative(20 * 1440), short(ago(20 * 1440)))
  // Something still to come is a date, not "just now".
  assert.equal(relative(-3000), short(ago(-3000)))
})

test('missing and malformed dates print nothing', () => {
  for (const value of [null, undefined, '', 'soon']) assert.equal(formatDate(value), '')
})

test('every library date shares the short format', () => {
  assert.equal(countdown('2999-03-02'), short(2999, 2, 2))
  const show = asDetail('tvshows', {
    id: '1',
    firstAired: '2019-09-01',
    seasons: [{ seasonNumber: 1, episodes: [{ episodeNumber: 1, airDate: '2019-09-01' }] }],
  })
  assert.equal(show.facts.find((fact) => fact.label === 'First aired').value, short(2019, 8, 1))
  assert.equal(show.rows[0].meta, short(2019, 8, 1))
})

test('an upcoming film shows its date, or its year without one', () => {
  assert.equal(releaseLabel({ releaseDate: '2999-03-02', year: 2999 }), short(2999, 2, 2))
  assert.equal(releaseLabel({ releaseDate: null, year: 2999 }), '2999')
  assert.equal(releaseLabel({}), '')
  const film = { id: '1', title: 'Far', releaseDate: '2999-03-02' }
  const facts = (upcoming) => asDetail('movies', { ...film, upcoming }).facts
  assert.deepEqual(facts(true), [{ label: 'Releases', value: short(2999, 2, 2) }])
  assert.deepEqual(facts(false), [{ label: 'Released', value: short(2999, 2, 2) }])
})

test('stored values read as words', () => {
  assert.equal(enumLabel('album'), 'Album')
  assert.equal(enumLabel('ep'), 'EP')
  assert.equal(enumLabel('download_failed'), 'Download failed')
  assert.equal(enumLabel('Returning Series'), 'Returning Series')
  assert.equal(enumLabel(null), '')
  const album = asDetail('albums', { id: '1', albumType: 'album' })
  assert.deepEqual(album.facts, [{ label: 'Release', value: 'Album' }])
})

test('films count down on the server clock around midnight, in both directions', (t) => {
  // It is 23:30 on March 14 here, and the server is already on March 15.
  t.mock.timers.enable({ apis: ['Date'], now: new Date(2024, 2, 14, 23, 30) })
  assert.equal(countdown('2024-03-15'), 'Tomorrow')
  assert.equal(countdown('2024-03-15', 0), 'Today')
  assert.equal(countdown('2024-03-16', 1), 'Tomorrow')
  assert.equal(countdown('2024-03-14', -1), undefined)
  // It is 00:30 on March 16 here, and the server is still on March 15.
  t.mock.timers.setTime(new Date(2024, 2, 16, 0, 30).getTime())
  assert.equal(countdown('2024-03-16'), 'Today')
  assert.equal(countdown('2024-03-15', 0), 'Today')
  assert.equal(countdown('2024-03-16', 1), 'Tomorrow')
  assert.equal(countdown('2024-03-18', 3), 'In 3 days')
  // Other media send no day count.
  assert.equal(countdown('2024-03-17', null), 'Tomorrow')
})
