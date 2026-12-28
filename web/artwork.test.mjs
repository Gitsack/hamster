import test from 'node:test'
import assert from 'node:assert/strict'
import { artworkUrl, isRemoteArtwork, isTmdbArtwork, releaseGroupCover } from './src/artwork.ts'

const cached = (raw, size = 'poster') =>
  '/api/v1/artwork?url=' + encodeURIComponent(raw) + '&size=' + size

test('allowlisted artwork hosts load through the server cache', () => {
  const tmdb = 'https://image.tmdb.org/t/p/original/abc.jpg'
  assert.equal(artworkUrl(tmdb, 'thumb'), cached(tmdb, 'thumb'))
  assert.equal(artworkUrl(tmdb), cached(tmdb, 'poster'))
  const caa = 'https://coverartarchive.org/release-group/1f0e/front-500'
  assert.equal(artworkUrl(caa, 'backdrop'), cached(caa, 'backdrop'))
  const ol = 'https://covers.openlibrary.org/b/id/123-L.jpg'
  assert.equal(artworkUrl(ol, 'original'), cached(ol, 'original'))
  assert.equal(artworkUrl('  ' + ol + '  ', 'thumb'), cached(ol, 'thumb'))
  // Query strings stay inside the encoded url parameter.
  const tricky = 'https://image.tmdb.org/t/p/w500/a.jpg?x=1&size=original#y'
  const out = new URL(artworkUrl(tricky, 'thumb'), 'http://hamster.local')
  assert.equal(out.searchParams.get('url'), tricky)
  assert.equal(out.searchParams.get('size'), 'thumb')
  assert.deepEqual([...out.searchParams.keys()], ['url', 'size'])
})

test('same-origin artwork is used as is', () => {
  for (const path of ['/api/v1/playback/artwork/42', '/api/v1/artwork?url=x&size=thumb'])
    assert.equal(artworkUrl(path, 'thumb'), path)
})

test('other hosts and unsafe addresses fall back to no artwork', () => {
  for (const raw of [
    undefined,
    null,
    '',
    '   ',
    'http://image.tmdb.org/t/p/w500/a.jpg',
    'https://image.tmdb.org:8443/t/p/w500/a.jpg',
    'https://user:pw@image.tmdb.org/t/p/w500/a.jpg',
    'https://image.tmdb.org.evil.example/a.jpg',
    'https://evil.example/image.tmdb.org/a.jpg',
    'https://archive.org/download/x/front.jpg',
    '//image.tmdb.org/t/p/w500/a.jpg',
    'javascript:alert(1)',
    'data:image/png;base64,AAAA',
    'relative.jpg',
  ])
    assert.equal(artworkUrl(raw, 'thumb'), undefined, String(raw))
})

test('recommendation and edition covers also go through the cache', () => {
  for (const raw of [
    'https://simkl.in/posters/1/abc_m.jpg',
    'https://images.justwatch.com/poster/4/s332/art.webp',
    'https://comicvine.gamespot.com/a/uploads/scale_large/1/2.jpg',
    'https://m.media-amazon.com/images/I/51abc.jpg',
  ])
    assert.equal(
      artworkUrl(raw, 'thumb'),
      '/api/v1/artwork?url=' + encodeURIComponent(raw) + '&size=thumb'
    )
})

test('artwork helpers recognise provider covers', () => {
  assert.equal(isRemoteArtwork('https://coverartarchive.org/release/x/front'), true)
  assert.equal(isRemoteArtwork('https://example.com/a.jpg'), false)
  assert.equal(isTmdbArtwork('https://image.tmdb.org/t/p/w500/a.jpg'), true)
  assert.equal(isTmdbArtwork('https://covers.openlibrary.org/b/id/1-L.jpg'), false)
  assert.equal(isTmdbArtwork(undefined), false)
  assert.equal(
    releaseGroupCover('a b'),
    'https://coverartarchive.org/release-group/a%20b/front-500'
  )
})
