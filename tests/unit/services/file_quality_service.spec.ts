import { test } from '@japa/runner'
import type QualityProfile from '#models/quality_profile'
import {
  assessFile,
  describeMediaInfo,
  describeMediaInfoParts,
  findProfileResolutionShortfall,
} from '#services/quality/file_quality_service'
import { blacklistService } from '#services/blacklist/blacklist_service'

test.group('file_quality_service | video display', () => {
  test('uses the exact frame once even when both stored labels disagree', ({ assert }) => {
    const info = {
      width: 1920,
      height: 820,
      resolution: '1080p',
      codec: 'h264',
      audioCodec: 'aac',
      audioChannels: 2,
    }
    const parts = describeMediaInfoParts(info, '2160p BluRay')
    assert.equal(parts.video, '1920 × 820 h264')
    assert.equal(parts.source, 'BluRay')
    assert.equal(parts.summary, '1920 × 820 · BluRay · h264 · AAC 2.0')
    assert.equal(describeMediaInfo(info, 'WEB-DL-1080p'), '1920 × 820 · WEB-DL · h264 · AAC 2.0')
  })

  test('omits a bare quality label when dimensions are known', ({ assert }) => {
    const info = { width: 3840, height: 2160 }
    for (const quality of ['2160p', '4K', 'UHD', 'Unknown', null]) {
      assert.equal(describeMediaInfo(info, quality), '3840 × 2160')
    }
  })

  test('prefers partial probe data to the filename and identifies unverified values', ({
    assert,
  }) => {
    assert.equal(describeMediaInfo({ height: 820 }, '2160p'), '820p')
    assert.equal(describeMediaInfo({ resolution: '720p' }, '1080p'), '720p')
    assert.equal(describeMediaInfo(null, 'WEB-DL-1080p'), '1080p (filename) · WEB-DL')
    assert.equal(describeMediaInfo({ codec: 'hevc' }, '720p'), '720p (filename) · hevc')
    assert.isNull(describeMediaInfo(null, 'Unknown'))
  })
})

test.group('file_quality_service | assessFile original language', () => {
  const profile = {
    name: '1080p',
    cutoff: 5,
    items: [{ id: 5, name: 'Web 1080p', allowed: true }],
    requirements: { requiredAudioLanguages: ['original'] },
  } as unknown as QualityProfile

  const englishFile = { width: 1920, height: 1080, audioLanguages: ['en'] }

  test('accepts a file in the title’s original language', ({ assert }) => {
    const assessment = assessFile(englishFile, 'Web 1080p', profile, 'tv', 'en')
    assert.isEmpty(assessment.issues)
    assert.isTrue(assessment.meetsProfile)
  })

  test('flags a file that is not in the original language', ({ assert }) => {
    const assessment = assessFile(englishFile, 'Web 1080p', profile, 'tv', 'ja')
    assert.lengthOf(assessment.issues, 1)
    assert.equal(assessment.issues[0].code, 'audio-language')
  })

  test('drops the rule when the original language is unknown', ({ assert }) => {
    const assessment = assessFile(englishFile, 'Web 1080p', profile, 'tv', null)
    assert.isEmpty(assessment.issues)
  })
})

test.group('file_quality_service | findProfileResolutionShortfall', () => {
  // The "Good" profile: lowest allowed bucket is 1080p
  const profile = {
    name: 'Good',
    items: [
      { id: 2, name: 'Bluray 1080p', allowed: true },
      { id: 5, name: 'Web 1080p', allowed: true },
      { id: 6, name: 'Web 720p', allowed: false },
      { id: 9, name: 'DVD', allowed: false },
    ],
  } as unknown as QualityProfile

  test('rejects an SD file for a 1080p profile', ({ assert }) => {
    const reason = findProfileResolutionShortfall(720, 300, profile)
    assert.isNotNull(reason)
    assert.include(reason!, 'Import rejected')
    assert.include(reason!, '720x300')
    assert.include(reason!, '1080p')
  })

  test('accepts a cropped scope 1080p file', ({ assert }) => {
    assert.isNull(findProfileResolutionShortfall(1920, 800, profile))
  })

  test('accepts a narrow 1080p file', ({ assert }) => {
    assert.isNull(findProfileResolutionShortfall(1440, 1080, profile))
  })

  test('rejects a cropped 720p file for a 1080p profile', ({ assert }) => {
    assert.isNotNull(findProfileResolutionShortfall(1280, 534, profile))
  })

  test('says nothing without a profile or a resolution', ({ assert }) => {
    assert.isNull(findProfileResolutionShortfall(720, 300, null))
    assert.isNull(findProfileResolutionShortfall(null, null, profile))
  })

  test('the rejection is blacklisted as an import failure', ({ assert }) => {
    const reason = findProfileResolutionShortfall(720, 300, profile)!
    assert.isTrue(blacklistService.shouldBlacklist(reason))
    assert.equal(blacklistService.determineFailureType(reason), 'import_failed')
  })
})

test.group('file_quality_service | assessFile resolution', () => {
  const profile = {
    name: '1080p',
    cutoff: 5,
    items: [{ id: 5, name: 'Web 1080p', allowed: true }],
    requirements: {},
  } as unknown as QualityProfile

  test('does not flag a cropped scope 1080p file', ({ assert }) => {
    const assessment = assessFile({ width: 1920, height: 800 }, 'Web 1080p', profile, 'movies')
    assert.isEmpty(assessment.issues)
  })

  test('flags an SD file', ({ assert }) => {
    const assessment = assessFile({ width: 720, height: 300 }, null, profile, 'movies')
    assert.lengthOf(assessment.issues, 1)
    assert.equal(assessment.issues[0].code, 'resolution')
  })
})
