import test from 'node:test'
import assert from 'node:assert/strict'
import {
  captionLine,
  cueTimes,
  fullLanguages,
  missingLanguages,
  missingText,
  quotaText,
  shifted,
  timingText,
  trackDetails,
} from './src/subtitleTracks.ts'

test('a preferred language is missing until a full track covers it', () => {
  const tracks = [
    { id: '2', source: 'embedded', language: 'de', forced: true },
    { id: '3', source: 'embedded', language: 'pt-br' },
  ]
  assert.deepEqual(missingLanguages(['de', 'pt'], fullLanguages(tracks)), ['de'])
  assert.deepEqual(missingLanguages(['pt-pt'], ['pt-br']), ['pt-pt'])
  assert.deepEqual(missingLanguages([], []), [])
  assert.equal(missingText(['de', 'en']), 'No German or English subtitles')
  assert.equal(missingText([]), '')
})

test('timing moves in steps, stays in range and reads plainly', () => {
  assert.equal(shifted(0, -100), -100)
  assert.equal(shifted(599950, 1000), 600000)
  assert.equal(timingText(0), 'In time')
  assert.equal(timingText(-1100), '1.1 s earlier')
  assert.equal(timingText(500), '0.5 s later')
})

test('cues move with the timing and the start of a converted stream', () => {
  assert.deepEqual(cueTimes(10, 12, 1.5), { start: 11.5, end: 13.5 })
  assert.deepEqual(cueTimes(10, 12, -11), { start: 0, end: 1 })
  assert.equal(cueTimes(10, 12, -12), undefined)
})

test('captions move above a menu only where it covers the video', () => {
  const video = { top: 0, bottom: 800, width: 1280, height: 800 }
  assert.equal(captionLine(video, { top: 800 }), undefined)
  assert.equal(captionLine(video, { top: 560 }), 50)
  assert.equal(captionLine(video, { top: 40 }), 0)
  assert.equal(captionLine({ ...video, height: 0 }, { top: 0 }), undefined)
})

test('the quota names what is left and when more arrive', () => {
  assert.equal(quotaText(null), '')
  assert.equal(quotaText({ remaining: 3, total: 20 }), '3 of 20 downloads left today')
  assert.equal(
    quotaText({ remaining: 0, resetsAt: 7200 }, 0),
    '0 downloads left today, more in 2 h'
  )
  assert.equal(quotaText({ remaining: 1, resetsAt: 7200 }, 9e9), '1 download left today')
})

test('details name the flags and where a track comes from', () => {
  assert.equal(
    trackDetails({ id: 'x', source: 'added', language: 'de', label: 'Release', forced: true }),
    'Forced · Added'
  )
  assert.equal(
    trackDetails({ id: '1', source: 'embedded', language: 'de', label: 'Commentary' }),
    'Commentary'
  )
})
