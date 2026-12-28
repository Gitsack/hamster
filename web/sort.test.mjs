import test from 'node:test'
import assert from 'node:assert/strict'
import { asItem } from './src/catalog.ts'
import { sortKey, sorted } from './src/sort.ts'

test('sort keys skip leading punctuation and English articles', () => {
  assert.equal(sortKey('The Beatles'), 'Beatles')
  assert.equal(sortKey('A Tribe Called Quest'), 'Tribe Called Quest')
  assert.equal(sortKey('An Evening'), 'Evening')
  assert.equal(sortKey('"Heroes"'), 'Heroes"')
  assert.equal(sortKey('...And Justice for All'), 'And Justice for All')
  assert.equal(sortKey('(What’s the Story) Morning Glory?'), 'What’s the Story) Morning Glory?')
  assert.equal(sortKey('¡Viva!'), 'Viva!')
  assert.equal(sortKey('Theory'), 'Theory')
  assert.equal(sortKey('A-ha'), 'A-ha')
  assert.equal(sortKey('The'), 'The')
  assert.equal(sortKey('???'), '???')
})

test('library lists sort titles naturally', () => {
  const albums = [
    '...Baby One More Time',
    'The Wall',
    '"Heroes"',
    'Abbey Road',
    'A Night at the Opera',
    '10 Songs',
    '2 Songs',
    '#1 Record',
  ].map((title, i) => asItem('albums', { id: String(i), title }))
  assert.deepEqual(
    sorted(albums, 'Name (A–Z)').map((item) => item.title),
    [
      '#1 Record',
      '2 Songs',
      '10 Songs',
      'Abbey Road',
      '...Baby One More Time',
      '"Heroes"',
      'A Night at the Opera',
      'The Wall',
    ]
  )
  const artists = ['The Who', 'ABBA', '"Weird Al" Yankovic'].map((title, i) =>
    asItem('albums', { id: String(i), title: 'x', artistName: title, artistId: 'a' + i })
  )
  assert.deepEqual(
    sorted(artists, 'Artist').map((item) => item.subtitle),
    ['ABBA', '"Weird Al" Yankovic', 'The Who']
  )
})
