import test from 'node:test'
import assert from 'node:assert/strict'
import { fixesFor, groupReports, playingFile, reasonLabel, reasonsFor } from './src/reports.ts'

const file = '00000000-0000-4000-8000-000000000001'

test('reasons suit the media type', () => {
  assert.deepEqual(reasonsFor('movies', { hasFile: true }), [
    'wont_play',
    'audio',
    'subtitles',
    'quality',
    'wrong_item',
    'details',
    'other',
  ])
  assert.ok(!reasonsFor('movies', { hasFile: true, kind: 'music_video' }).includes('subtitles'))
  assert.ok(!reasonsFor('albums', { hasFile: true }).includes('audio'))
  assert.deepEqual(reasonsFor('artists', { hasFile: true }), ['missing', 'details', 'other'])
})
test('a title without a file cannot fail to play', () => {
  assert.deepEqual(reasonsFor('movies', { hasFile: false }), ['details', 'other'])
  assert.deepEqual(reasonsFor('tvshows', { hasFile: false }), ['missing', 'details', 'other'])
})
test('one episode or track cannot miss episodes', () => {
  assert.ok(reasonsFor('tvshows', { hasFile: true }).includes('missing'))
  assert.ok(!reasonsFor('tvshows', { hasFile: true, part: true }).includes('missing'))
})
test('reasons read naturally', () => {
  assert.equal(reasonLabel('wont_play', 'books', 'comic'), 'Won’t open')
  assert.equal(reasonLabel('wont_play', 'books', 'audiobook'), 'Won’t play')
  assert.equal(reasonLabel('quality', 'books', 'manga'), 'Hard to read')
  assert.equal(reasonLabel('quality', 'albums'), 'Sounds bad')
  assert.equal(reasonLabel('missing', 'authors', 'manga'), 'Volumes are missing')
  assert.equal(reasonLabel('wrong_item', 'tvshows'), 'Not the right episode')
})
test('the player reports the file it plays', () => {
  assert.deepEqual(playingFile('/api/v1/playback/episode/' + file), {
    section: 'tvshows',
    kind: undefined,
    playing: { kind: 'episode', id: file },
  })
  assert.equal(playingFile('/api/v1/playback/audiobook/' + file).kind, 'audiobook')
  assert.equal(playingFile('https://example.test/x.mp4'), undefined)
})
test('duplicates become one entry and other parts are linked', () => {
  const row = (id, itemId, partId = null, resolvedAt = null) => ({ id, itemId, partId, resolvedAt })
  const groups = groupReports([
    row('1', 'show', 'e1'),
    row('2', 'film'),
    row('3', 'show', 'e1'),
    row('4', 'show', 'e2'),
  ])
  assert.deepEqual(
    groups.map((g) => [g.reports.map((r) => r.id), g.related]),
    [
      [['1', '3'], 1],
      [['2'], 0],
      [['4'], 1],
    ]
  )
  // Answered at different times: two entries.
  assert.equal(groupReports([row('1', 'film', null, 'a'), row('2', 'film', null, 'b')]).length, 2)
})
test('fixes follow the reasons', () => {
  const fixes = (section, kind, ...list) => fixesFor(list.map((reason) => ({ section, kind, reason })))
  assert.deepEqual(fixes('movies', 'movie', 'audio'), ['releases', 'files'])
  assert.deepEqual(fixes('movies', 'movie', 'details'), ['metadata', 'edit'])
  assert.deepEqual(fixes('movies', 'movie', 'details', 'audio'), [
    'releases',
    'metadata',
    'edit',
    'files',
  ])
  assert.deepEqual(fixes('tvshows', null, 'missing'), ['releases', 'metadata', 'files'])
  assert.deepEqual(fixes('movies', 'movie', 'quality'), ['releases', 'edit', 'files'])
  assert.deepEqual(fixes('books', 'comic', 'details'), [])
  assert.deepEqual(fixes('albums', null, 'other'), ['releases', 'metadata', 'files'])
  assert.deepEqual(fixes('artists', null, 'missing'), ['metadata'])
})
