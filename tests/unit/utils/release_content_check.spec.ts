import { test } from '@japa/runner'
import { claimedCodec, claimedTier, findContentMismatch } from '#utils/release_content_check'

const FLUX = 'The.Family.Stone.2005.1080p.DSNP.WEB-DL.DDP5.1.H.264-FLUX'

test.group('findContentMismatch', () => {
  test('rejects a 2160p HEVC file posted as a 1080p H.264 release', ({ assert }) => {
    const error = findContentMismatch(
      FLUX,
      { width: 3840, height: 2160, videoCodec: 'hevc', durationSec: 7092 },
      103
    )
    assert.isNotNull(error)
    assert.include(error!, '1080p')
    assert.include(error!, 'HEVC')
  })

  test('accepts a file that matches its release', ({ assert }) => {
    assert.isNull(
      findContentMismatch(
        FLUX,
        { width: 1920, height: 1040, videoCodec: 'h264', durationSec: 103 * 60 },
        103
      )
    )
  })

  test('treats cropped and pillarboxed frames as their nominal resolution', ({ assert }) => {
    const facts = { videoCodec: 'hevc', durationSec: 6000 }
    assert.isNull(findContentMismatch('M.2010.1080p.x265', { ...facts, width: 1920, height: 800 }))
    assert.isNull(findContentMismatch('M.2010.1080p.x265', { ...facts, width: 1440, height: 1080 }))
    assert.isNull(findContentMismatch('M.2010.2160p.x265', { ...facts, width: 3840, height: 1600 }))
    assert.isNull(findContentMismatch('M.2010.720p.x265', { ...facts, width: 1280, height: 534 }))
  })

  test('allows extended cuts but not a different-length film', ({ assert }) => {
    const facts = { width: 1920, height: 1080, videoCodec: 'h264' }
    assert.isNull(
      findContentMismatch('M.2001.1080p.x264', { ...facts, durationSec: 228 * 60 }, 178)
    )
    assert.isNotNull(
      findContentMismatch('M.2001.1080p.x264', { ...facts, durationSec: 44 * 60 }, 110)
    )
  })

  test('checks nothing the release name does not claim', ({ assert }) => {
    assert.isNull(
      findContentMismatch('Some Movie 2010', {
        width: 3840,
        height: 2160,
        videoCodec: 'av1',
        durationSec: 6000,
      })
    )
  })
})

test.group('release claims', () => {
  test('explicit resolution wins over 4K/UHD source tags', ({ assert }) => {
    assert.equal(claimedTier('M.1999.4K.Remastered.1080p.BluRay.x264'), 1080)
    assert.equal(claimedTier('M.1999.UHD.BluRay.1080p.x265'), 1080)
    assert.equal(claimedTier('M.1999.UHD.BluRay.x265'), 2160)
  })

  test('reads codec in dotted, spaced and plain forms', ({ assert }) => {
    assert.equal(claimedCodec(FLUX), 'h264')
    assert.equal(claimedCodec('The Family Stone 2005 1080p DSNP WEB-DL DDP5 1 H 264-FLUX'), 'h264')
    assert.equal(claimedCodec('M.2020.2160p.WEB-DL.HEVC-GRP'), 'hevc')
    assert.equal(claimedCodec('M.2020.1080p.x265'), 'hevc')
    assert.isNull(claimedCodec('M.2020.1080p.WEB-DL'))
  })
})
