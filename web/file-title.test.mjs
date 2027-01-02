import assert from 'node:assert/strict'
import test from 'node:test'
import { fileTitle } from './src/fileTitle.ts'

test('suggests a search term from a library path', () => {
  for (const [path, kind, expected] of [
    ['Brass Weather (2009)/movie.mkv', 'movie', 'Brass Weather'],
    ['Brass.Weather.2009.720p.WEB.mkv', 'movie', 'Brass Weather'],
    ['Films/Paper Tides.1080p.BluRay.x264.mkv', 'movie', 'Paper Tides'],
    // A title may start with, or be, a year.
    ['1917 (2019)/1917.2019.mkv', 'movie', '1917'],
    ['2012.mkv', 'movie', '2012'],
    ['The Low Tides/Encore at Dawn (2001)/01 Encore.flac', 'track', 'Encore at Dawn'],
    ['Encore.mp3', 'track', 'Encore'],
    ['Mira Vale - The Salt Atlas.epub', 'book', 'Mira Vale - The Salt Atlas'],
    ['Mira Vale/The Salt Atlas (2019).epub', 'book', 'The Salt Atlas'],
  ])
    assert.equal(fileTitle(path, kind), expected, path)
})
