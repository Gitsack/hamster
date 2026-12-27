import test from 'node:test'
import assert from 'node:assert/strict'
import { asItem } from './src/catalog.ts'
import { filterFields, matchesFilters } from './src/libraryFilters.ts'

test('movie filters combine inclusive thresholds and exclude unknown values', () => {
  const film = asItem('movies', { id: 'm', rating: 7, runtime: 90, year: 1999, posterUrl: 'a' })
  const filters = { decade: '1990', runtime: '90', rating: '7', artwork: 'with' }
  assert.ok(matchesFilters(film, filters))
  for (const change of [
    { year: 2000 },
    { rating: 6.9 },
    { runtime: 91 },
    { posterUrl: null },
    { runtime: null },
    { runtime: 0 },
    { rating: null },
    { year: null },
  ])
    assert.equal(matchesFilters({ ...film, ...change }, filters), false)
  assert.ok(matchesFilters({ ...film, posterUrl: null }, { artwork: 'without' }))
  assert.ok(matchesFilters(film, { runtime: '', rating: '', decade: '' }))
})

test('book filter options normalize formats and retain selections when a file disappears', () => {
  const books = ['mobi', ' EPUB', 'epub'].map((format, i) =>
    asItem('books', { id: String(i), file: { format }, year: 2001 + 6 * i })
  )
  const fields = filterFields('books', books)
  assert.deepEqual(
    fields.find((f) => f.key === 'format').choices.map(([value]) => value),
    ['EPUB', 'MOBI']
  )
  assert.deepEqual(
    fields.find((f) => f.key === 'decade').choices.map(([value]) => value),
    ['2010', '2000']
  )
  assert.equal(books.filter((item) => matchesFilters(item, { format: 'EPUB' })).length, 2)
  const refreshed = filterFields('books', [], { format: 'EPUB' })
  assert.deepEqual(refreshed.find((f) => f.key === 'format').choices, [['EPUB', 'EPUB']])
})

test('creator filters use owned releases, independent of monitoring', () => {
  const artist = asItem('artists', { id: 'a', ownedAlbumCount: 1 })
  const author = asItem('authors', { id: 'b', monitored: true, requestedBookCount: 2 })
  assert.ok(matchesFilters(artist, { owned: 'yes' }))
  assert.ok(matchesFilters(author, { owned: 'no' }))
  assert.deepEqual(
    filterFields('authors', [author]).map((f) => f.key),
    ['owned', 'artwork']
  )
})
