import { test } from '@japa/runner'
import Movie from '#models/movie'
import QualityProfile from '#models/quality_profile'
import type { UnifiedSearchResult } from '#services/indexers/indexer_manager'
import {
  doesTvReleaseTitleMatch,
  isExpectedSkip,
  requestedSearchTask,
} from '#services/tasks/requested_search_task'

test.group('doesTvReleaseTitleMatch', () => {
  test('matches exact title with S01E01', ({ assert }) => {
    assert.isTrue(doesTvReleaseTitleMatch('Breaking.Bad.S01E01.720p', 'Breaking Bad'))
  })

  test('matches title followed by episode name', ({ assert }) => {
    assert.isTrue(doesTvReleaseTitleMatch('Friends S01E01 The Pilot', 'Friends'))
  })

  test('matches title with year before season pattern', ({ assert }) => {
    assert.isTrue(
      doesTvReleaseTitleMatch(
        'Matlock.2024.S01E08.No.No.Monsters.1080p.AMZN.WEB-DL.DDP5.1.H.264-FLUX',
        'Matlock'
      )
    )
    assert.isTrue(doesTvReleaseTitleMatch('Doctor Who 2005 Season 1', 'Doctor Who'))
  })

  test('rejects a year followed by something other than a season', ({ assert }) => {
    assert.isFalse(doesTvReleaseTitleMatch('Matlock 2024 1080p WEB-DL', 'Matlock'))
  })

  test('never matches an alternate title that normalizes to nothing', ({ assert }) => {
    assert.isFalse(doesTvReleaseTitleMatch('Matlock.2024.S01E08.1080p', '老练律师'))
  })

  test('prevents "Friends with Benefits" matching "Friends"', ({ assert }) => {
    assert.isFalse(doesTvReleaseTitleMatch('Friends with Benefits S01E01', 'Friends'))
  })

  test('prevents "My Friends" matching "Friends"', ({ assert }) => {
    assert.isFalse(doesTvReleaseTitleMatch('My Friends S01E01', 'Friends'))
  })

  test('matches when release uses dots as separators', ({ assert }) => {
    assert.isTrue(doesTvReleaseTitleMatch('Breaking.Bad.S01E01.720p', 'Breaking Bad'))
  })

  test('matches with "season" keyword', ({ assert }) => {
    assert.isTrue(doesTvReleaseTitleMatch('Breaking Bad Season 1 Episode 1', 'Breaking Bad'))
  })

  test('rejects when no season pattern follows title', ({ assert }) => {
    assert.isFalse(doesTvReleaseTitleMatch('Breaking Bad 720p Deleted Scenes', 'Breaking Bad'))
  })

  test('handles case-insensitive matching', ({ assert }) => {
    assert.isTrue(doesTvReleaseTitleMatch('BREAKING.BAD.S01E01', 'Breaking Bad'))
  })

  test('matches accented show titles', ({ assert }) => {
    assert.isTrue(doesTvReleaseTitleMatch('Elite.S01E01.1080p', 'Élite'))
    assert.isTrue(doesTvReleaseTitleMatch('L.Agence.S01E01.1080p', "L'Agence"))
  })

  test('rejects shorter release than expected title', ({ assert }) => {
    assert.isFalse(doesTvReleaseTitleMatch('Break S01E01', 'Breaking Bad'))
  })
})

test.group('requested_search_task | isExpectedSkip', () => {
  test('treats grab guard conditions as skips, not failures', ({ assert }) => {
    // Every one of these is grab() declining a release on purpose. Counting them
    // as task errors marked healthy search runs as failed.
    assert.isTrue(isExpectedSkip(new Error('This release has already been downloaded.')))
    assert.isTrue(isExpectedSkip(new Error('This release has failed repeatedly; skipping.')))
    assert.isTrue(
      isExpectedSkip(
        new Error('A download for this item completed recently. Use manual search to re-grab.')
      )
    )
    assert.isTrue(isExpectedSkip(new Error('Episode already has a file')))
    assert.isTrue(isExpectedSkip(new Error('Movie already has a file')))
    assert.isTrue(isExpectedSkip(new Error('File already exists in library')))
  })

  test('treats real faults as failures', ({ assert }) => {
    assert.isFalse(isExpectedSkip(new Error('No enabled download client configured')))
    assert.isFalse(isExpectedSkip(new Error('Could not reach indexer NZBFinder to fetch the NZB')))
    assert.isFalse(isExpectedSkip(new Error('Indexer returned HTTP 500 for the NZB')))
    assert.isFalse(isExpectedSkip(new Error('Unknown error')))
  })

  test('handles non-Error values without throwing', ({ assert }) => {
    assert.isFalse(isExpectedSkip(undefined))
    assert.isTrue(isExpectedSkip('This release has already been downloaded.'))
  })
})

const release = (title: string, size: number): UnifiedSearchResult => ({
  id: title,
  title,
  indexer: 'Test',
  indexerId: '1',
  size,
  publishDate: '2026-01-01',
  downloadUrl: `http://example.test/${title}`,
  protocol: 'usenet',
  source: 'direct',
})

test.group('requested_search_task | selectBestReleaseForMovie', () => {
  test('never picks a different film, however good its quality', async ({ assert }) => {
    const movie = new Movie()
    movie.title = 'Léon: The Professional'
    movie.originalTitle = 'Léon'
    movie.qualityProfileId = null

    const wrong = release('The.Next.Karate.Kid.1994.1080p.BluRay.REMUX.AVC-EPSiLON', 24_780_378_000)
    const right = release('Leon.1994.720p.BluRay.x264-GRP', 6_000_000_000)

    const both = await requestedSearchTask.selectBestReleaseForMovie(movie, [wrong, right])
    assert.equal(both.release?.title, right.title)

    const onlyWrong = await requestedSearchTask.selectBestReleaseForMovie(movie, [wrong])
    assert.isNull(onlyWrong.release)
    assert.isNotNull(onlyWrong.reason)
  })

  test("applies a profile's original-language rule", async ({ assert }) => {
    const profile = new QualityProfile()
    profile.id = '00000000-0000-0000-0000-000000000000'
    profile.name = 'Original audio'
    profile.items = [{ id: 2, name: 'Bluray 1080p', allowed: true }]
    profile.cutoff = 2
    profile.upgradeAllowed = false
    profile.minSizeMb = null
    profile.maxSizeMb = null
    profile.requirements = { requiredAudioLanguages: ['original'] }

    const movie = new Movie()
    movie.title = 'Run Lola Run'
    movie.originalTitle = 'Lola rennt'
    movie.originalLanguage = 'de'
    movie.year = 1998
    movie.qualityProfileId = profile.id

    const french = release('Run.Lola.Run.1998.FRENCH.1080p.BluRay.x264-GRP', 12_000_000_000)
    const german = release('Lola.rennt.1998.GERMAN.1080p.BluRay.x264-GRP', 8_000_000_000)

    const originalFind = QualityProfile.find
    QualityProfile.find = (async () => profile) as unknown as typeof QualityProfile.find
    try {
      const both = await requestedSearchTask.selectBestReleaseForMovie(movie, [french, german])
      assert.equal(both.release?.title, german.title)
      const onlyFrench = await requestedSearchTask.selectBestReleaseForMovie(movie, [french])
      assert.isNull(onlyFrench.release)
    } finally {
      QualityProfile.find = originalFind
    }
  })
})
