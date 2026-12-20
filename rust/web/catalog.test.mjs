import test from 'node:test'
import assert from 'node:assert/strict'
import { legacyRoute } from './src/routes.ts'
import { sorted, sortOptions } from './src/sort.ts'
import { asItem, asDetail } from './src/catalog.ts'

test('TV detail preserves library progress and groups specials separately', () => {
  const tv = asItem('tvshows', { id: '1', episodeCount: 10, downloadedEpisodeCount: 3 })
  assert.equal(tv.progress, '3 / 10 episodes')
  assert.equal(tv.partial, true)
  const detail = asDetail(
    'tvshows',
    {
      id: '1',
      seasons: [{ seasonNumber: 0, episodes: [{ episodeNumber: 1, title: null, hasFile: true }] }],
    },
    tv
  )
  assert.equal(detail.rows[0].group, 'Specials')
  assert.equal(detail.rows[0].available, true)
  assert.equal(detail.progress, tv.progress)
})

test('album detail maps files by track reference and links the artist', () => {
  const album = asDetail('albums', {
    id: '1',
    artistId: '2',
    artistName: 'North',
    trackCount: 1,
    fileCount: 1,
    tracks: [
      {
        title: 'Day',
        trackNumber: 1,
        discNumber: 2,
        durationMs: 119800,
        trackFileId: 'f',
        hasFile: true,
      },
    ],
    trackFiles: [
      { id: 'other', format: 'MP3' },
      { id: 'f', format: 'FLAC' },
    ],
  })
  assert.equal(album.partial, false)
  assert.deepEqual(album.creator, { section: 'artists', id: '2', title: 'North' })
  assert.equal(album.rows[0].meta, '2:00 · FLAC')
  assert.equal(album.rows[0].group, 'Disc 2')
})

test('an author links to a book even when it is outside the filtered collection', () => {
  const author = asDetail('authors', {
    id: '1',
    name: 'Alex',
    books: [{ id: '2', title: 'Snow', hasFile: false }],
  })
  assert.deepEqual(author.rows[0].target, { section: 'books', id: '2' })
  const book = asDetail('books', {
    id: '2',
    title: 'Snow',
    author: { id: '1', name: 'Alex' },
    seriesName: 'Winter',
    seriesPosition: 0,
  })
  assert.deepEqual(book.creator, { section: 'authors', id: '1', title: 'Alex' })
  assert.equal(book.facts[0].value, 'Winter #0')
  assert.deepEqual(book.genres, [])
})

test('artist discography keeps release IDs and availability separate from artist counts', () => {
  const artist = asDetail('artists', {
    id: '1',
    name: 'Alex',
    albums: [{ id: '3', title: 'Snow', fileCount: 0 }],
  })
  assert.equal(artist.rows[0].available, false)
  assert.deepEqual(artist.rows[0].target, { section: 'albums', id: '3' })
})

test('legacy dashboard, media and library bookmarks open the corresponding view', () => {
  const id = '00000000-0000-0000-0000-000000000001'
  assert.equal(
    legacyRoute('/discover/tv/genre', '?genreId=80&sortBy=vote_average.desc'),
    'tools/discover/tvshows?genreId=80&sortBy=vote_average.desc&lane=genre'
  )
  assert.equal(legacyRoute('/dashboard', ''), 'tools/overview')
  assert.equal(legacyRoute('/settings/download-clients', ''), 'tools/download-clients')
  assert.equal(legacyRoute('/settings/profile', ''), 'tools/account')
  assert.equal(
    legacyRoute('/activity/history', '?event=failures'),
    'tools/activity/history?event=failures'
  )
  assert.equal(
    legacyRoute('/search', '?mode=music&type=album&q=Simon%20%26%20Garfunkel'),
    'tools/discover/albums?q=Simon%20%26%20Garfunkel'
  )
  assert.equal(legacyRoute('/tvshow/' + id, ''), 'tvshows/' + id)
  assert.equal(legacyRoute('/library', '?tab=missing'), 'tools/missing')
  assert.equal(legacyRoute('/library', '?tab=music&view=files'), 'tools/tracks')
  assert.equal(legacyRoute('/movie/bad-id', ''), undefined)
})

test('library sort keeps unknown values last, compares numbers and distinguishes file dates', () => {
  const rows = [
    {
      title: 'Part 10',
      year: 1990,
      addedAt: '2010-01-01',
      fileAddedAt: '2020-01-01',
      file: { size: '25' },
    },
    { title: 'Unknown' },
    {
      title: 'Part 2',
      year: 2022,
      addedAt: '2018-01-01',
      fileAddedAt: '2019-01-01',
      file: { size: '100' },
    },
  ]
  const titles = (order, files = false) => sorted(rows, order, files).map((item) => item.title)
  assert.deepEqual(titles('Newest Year'), ['Part 2', 'Part 10', 'Unknown'])
  assert.deepEqual(titles('Oldest Year'), ['Part 10', 'Part 2', 'Unknown'])
  assert.deepEqual(titles('Name (A–Z)'), titles('Newest Year'))
  assert.deepEqual(titles('File Size', true), titles('Newest Year'))
  assert.equal(titles('Recently Added', true)[0], 'Part 10')
  assert.equal(titles('Recently Added')[0], 'Part 2')
  assert.ok(sortOptions('books-files').includes('File Size'))
  assert.ok(!sortOptions('books').includes('File Size'))
})
