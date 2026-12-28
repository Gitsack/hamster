import test from 'node:test'
import assert from 'node:assert/strict'
import { decodable } from './src/playable.ts'

// Answers like Chromium without HEVC or AC-3 decoders.
const chromium = {
  canPlayType(type) {
    const [mime, codecs = ''] = type.split('; codecs=')
    if (!['video/mp4', 'video/webm'].includes(mime)) return ''
    const known = ['avc1.640028', 'mp4a.40.2', 'opus', 'vp09.00.40.08', 'av01.0.08M.08']
    const list = codecs.replaceAll('"', '').split(', ').filter(Boolean)
    return list.every((c) => known.includes(c)) ? (list.length ? 'probably' : 'maybe') : ''
  },
  isTypeSupported: () => false,
}

test('Matroska with HEVC and AC-3 is transcoded before direct play', () => {
  const info = { container: 'video/x-matroska', codecs: ['hvc1.1.6.L120.90', 'ac-3'] }
  assert.equal(decodable(info, chromium), false)
  // One undecodable stream is enough: AC-3 alone would play without sound.
  assert.equal(decodable({ ...info, codecs: ['avc1.640028', 'ac-3'] }, chromium), false)
})

test('codecs the browser decodes play directly, in Matroska too', () => {
  assert.equal(
    decodable({ container: 'video/x-matroska', codecs: ['avc1.640028', 'mp4a.40.2'] }, chromium),
    true
  )
  assert.equal(decodable({ container: 'video/mp4', codecs: ['avc1.640028'] }, chromium), true)
})

test('containers without a browser demuxer transcode even without codecs', () => {
  assert.equal(decodable({ container: 'video/x-msvideo', codecs: null }, chromium), false)
  assert.equal(decodable({ container: 'video/mp2t' }, chromium), false)
})

test('unknown codecs leave the decision to direct play and its fallback', () => {
  assert.equal(decodable({ container: 'video/x-matroska', codecs: null }, chromium), undefined)
  assert.equal(decodable({ container: 'video/mp4', codecs: [] }, chromium), undefined)
  assert.equal(decodable({}, chromium), undefined)
})

test('Media Source support counts when canPlayType is unsure', () => {
  const mse = {
    canPlayType: (t) => (t === 'video/mp4' ? 'maybe' : ''),
    isTypeSupported: () => true,
  }
  assert.equal(decodable({ container: 'video/mp4', codecs: ['hvc1.1.6.L120.90'] }, mse), true)
})
