import { test } from '@japa/runner'
import Movie from '#models/movie'
import Episode from '#models/episode'
import TvShow from '#models/tv_show'
import { downloadManager } from '#services/download_clients/download_manager'
import type { UnifiedSearchResult } from '#services/indexers/indexer_manager'
import {
  isWantedEpisodeRelease,
  isWantedMovieRelease,
  rssSyncTask,
  type WantedItem,
} from '#services/tasks/rss_sync_task'

function movie(title: string, year: number, originalTitle = title): Movie {
  const m = new Movie()
  m.title = title
  m.originalTitle = originalTitle
  m.year = year
  return m
}

function release(title: string): UnifiedSearchResult {
  return {
    id: title,
    title,
    indexer: 'Test',
    indexerId: '1',
    size: 5_000_000_000,
    publishDate: '2026-01-01',
    downloadUrl: `http://example.test/${title}`,
    protocol: 'usenet',
    source: 'direct',
  }
}

test.group('rss_sync_task | isWantedMovieRelease', () => {
  test('matches accented titles and the original title', ({ assert }) => {
    const leon = movie('Léon: The Professional', 1994, 'Léon')
    assert.isTrue(isWantedMovieRelease('Leon.The.Professional.1994.1080p.BluRay', leon))
    assert.isTrue(isWantedMovieRelease('Leon.1994.1080p.BluRay', leon))
  })

  test('rejects a longer title that ends in the wanted one', ({ assert }) => {
    assert.isFalse(
      isWantedMovieRelease(
        'Boonie.Bears.The.Hidden.Protector.2026.2160p.WEB-DL.DDP2.0.H.265-HDSWEB',
        movie('Protector', 2026)
      )
    )
  })

  test('needs the right year', ({ assert }) => {
    const taxi = movie('Taxi', 1998)
    assert.isFalse(isWantedMovieRelease('Taxi.2004.1080p.BluRay', taxi))
    assert.isFalse(isWantedMovieRelease('Taxi.1080p.BluRay', taxi))
  })
})

test.group('rss_sync_task | isWantedEpisodeRelease', () => {
  const episode = new Episode()
  episode.seasonNumber = 1
  episode.episodeNumber = 2
  const show = new TvShow()
  show.title = 'Friends'
  show.originalTitle = null
  show.alternateTitles = ['Les Amis']
  episode.$setRelated('tvShow', show)

  test('matches the show and its alternate titles', ({ assert }) => {
    assert.isTrue(isWantedEpisodeRelease('Friends.S01E02.1080p', episode))
    assert.isTrue(isWantedEpisodeRelease('Les.Amis.S01E02.1080p', episode))
  })

  test('rejects other shows and other episodes', ({ assert }) => {
    assert.isFalse(isWantedEpisodeRelease('My.Friends.S01E02.1080p', episode))
    assert.isFalse(isWantedEpisodeRelease('Friends.S01E03.1080p', episode))
    assert.isFalse(isWantedEpisodeRelease('Friends.S01E021.1080p', episode))
  })
})

test.group('rss_sync_task | grabWanted', (group) => {
  const originalGrab = downloadManager.grab
  let grabs: string[] = []

  group.each.setup(() => {
    grabs = []
    downloadManager.grab = (async (request: { title: string }) => {
      grabs.push(request.title)
    }) as unknown as typeof downloadManager.grab
    return () => {
      downloadManager.grab = originalGrab
    }
  })

  const wanted: WantedItem = {
    label: 'Taxi',
    mediaType: 'movies',
    qualityProfileId: null,
    matches: (title) => isWantedMovieRelease(title, movie('Taxi', 1998)),
    target: { movieId: 'movie-1' },
  }

  test('skips a cinema rip', async ({ assert }) => {
    assert.equal(await rssSyncTask.grabWanted([wanted], [release('Taxi.1998.1080p.CAM.x264')]), 0)
    assert.deepEqual(grabs, [])
  })

  test('grabs one release, the best of the feed', async ({ assert }) => {
    const feed = [
      release('Taxi.1998.1080p.CAM.x264'),
      release('Taxi.1998.720p.HDTV.x264'),
      release('Taxi.1998.1080p.BluRay.x264'),
    ]
    assert.equal(await rssSyncTask.grabWanted([wanted], feed), 1)
    assert.deepEqual(grabs, ['Taxi.1998.1080p.BluRay.x264'])
  }).timeout(5000)
})
