import test from 'node:test'
import assert from 'node:assert/strict'
import { keyTurn, readable, savedView, swipeTurn, tapTurn, turned } from './src/reader.ts'
import { asDetail } from './src/catalog.ts'

test('manga reads right to left until the reader is told otherwise', () => {
  assert.deepEqual(savedView('manga'), { layout: 'pages', rtl: true, fit: 'page' })
  assert.equal(savedView('comic').rtl, false)
  assert.equal(savedView('manga', '{"rtl":false,"layout":"strip","fit":"width"}').rtl, false)
  assert.deepEqual(savedView('comic', '{broken'), savedView('comic'))
  assert.deepEqual(savedView('comic', '{"layout":"x","rtl":"yes"}'), savedView('comic'))
})

test('arrows and tap zones follow the reading direction', () => {
  assert.equal(keyTurn('ArrowRight', false), 'next')
  assert.equal(keyTurn('ArrowRight', true), 'previous')
  assert.equal(keyTurn('ArrowLeft', true), 'next')
  assert.equal(keyTurn('a', true), undefined)
  assert.equal(tapTurn(10, 390, false), 'previous')
  assert.equal(tapTurn(10, 390, true), 'next')
  assert.equal(tapTurn(195, 390, true), undefined)
  assert.equal(turned(1, 'previous', 8), 1)
  assert.equal(turned(8, 'next', 8), 8)
  assert.equal(turned(3, 'last', 8), 8)
})

test('swipes follow the finger, and other movements do nothing', () => {
  assert.equal(swipeTurn(-80, 10, 200, false), 'next')
  assert.equal(swipeTurn(80, 10, 200, false), 'previous')
  assert.equal(swipeTurn(80, 10, 200, true), 'next')
  for (const [dx, dy, ms] of [
    [-20, 0, 100],
    [-80, 70, 200],
    [-80, 0, 2000],
  ])
    assert.equal(swipeTurn(dx, dy, ms, false), undefined)
})

test('only files the server can open for the reader are readable', () => {
  assert.ok(['a.cbz', 'a.CBR', 'b/c.cb7', 'x.pdf', 'novel.EPUB'].every(readable))
  assert.ok(!['a.mobi', 'pdf', 'a.pdf.txt', undefined, null].some(readable))
  const file = (path) => ({ id: 'f', path, size: 1 })
  const book = (kind, path) =>
    asDetail('books', { id: '1', title: 'A', kind, bookFile: file(path) })
  assert.equal(book('magazine', 'a.pdf').readerFile, 'f')
  assert.equal(book('ebook', 'a.epub').readerFile, 'f')
  assert.equal(book('ebook', 'a.azw3').readerFile, undefined)
  const series = asDetail('authors', {
    id: '1',
    name: 'Night Post',
    kind: 'comic',
    books: [
      { id: '2', title: 'One', kind: 'comic', hasFile: true, file: file('1.cbz') },
      { id: '3', title: 'Two', kind: 'comic', hasFile: false, file: null },
    ],
  })
  assert.deepEqual(
    series.rows.map((row) => row.readerFile),
    ['f', undefined]
  )
})
