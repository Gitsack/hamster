import Indexer from '#models/indexer'
import { isAlbumRelease, isBookRelease, isMovieRelease } from '#utils/release_match'
import Album from '#models/album'
import Movie from '#models/movie'
import Book from '#models/book'
import Episode from '#models/episode'
import Download from '#models/download'
import {
  newznabService,
  type NewznabIndexerConfig,
  type NewznabSearchResult,
} from '#services/indexers/newznab_service'
import { downloadManager } from '#services/download_clients/download_manager'
import { blacklistService } from '#services/blacklist/blacklist_service'
import type { UnifiedSearchResult } from '#services/indexers/indexer_manager'
import type { MediaType } from '#services/quality/quality_parser'
import {
  doesTvReleaseTitleMatch,
  isExpectedSkip,
  loadQualityProfile,
  movieTitles,
  selectRelease,
} from '#services/tasks/requested_search_task'

export interface RssSyncResult {
  indexersChecked: number
  releasesFound: number
  grabbed: number
  errors: string[]
}

// Category ranges for different media types
const MUSIC_CATEGORIES = [3000, 3010, 3020, 3030, 3040, 3050, 3060]
const MOVIE_CATEGORIES = [2000, 2010, 2020, 2030, 2040, 2045, 2050, 2060]
const TV_CATEGORIES = [5000, 5010, 5020, 5030, 5040, 5045, 5050, 5060, 5070, 5080]
const BOOK_CATEGORIES = [7000, 7010, 7020, 7030, 7040, 7050, 8010]

/** Something requested but missing, and how to recognize a release of it. */
export interface WantedItem {
  label: string
  mediaType: MediaType
  qualityProfileId: string | null
  originalLanguage?: string | null
  matches: (releaseTitle: string) => boolean
  /** The columns tying the download to its library item */
  target: {
    albumId?: string
    movieId?: string
    tvShowId?: string
    episodeId?: string
    bookId?: string
  }
}

/**
 * The feed is everything newly posted, not an answer to a query, so a title
 * alone identifies nothing: the release has to name the year as well.
 */
export function isWantedMovieRelease(releaseTitle: string, movie: Movie): boolean {
  return isMovieRelease(releaseTitle, movieTitles(movie), { year: movie.year, requireYear: true })
}

/** `episode.tvShow` must be preloaded. */
export function isWantedEpisodeRelease(releaseTitle: string, episode: Episode): boolean {
  const pad = (n: number) => String(n).padStart(2, '0')
  const number = new RegExp(
    `s${pad(episode.seasonNumber)}e${pad(episode.episodeNumber)}(?!\\d)`,
    'i'
  )
  if (!number.test(releaseTitle)) return false

  const show = episode.tvShow
  const titles = [show.title, show.originalTitle, ...(show.alternateTitles || [])]
  return titles.some((title) => title && doesTvReleaseTitleMatch(releaseTitle, title))
}

class RssSyncTask {
  private isRunning = false

  /**
   * Start the RSS sync (called by TaskScheduler - does nothing, scheduler handles timing)
   */
  start(_intervalMinutes?: number) {
    // No-op: TaskScheduler handles the interval
  }

  /**
   * Stop the RSS sync
   */
  stop() {
    // No-op: TaskScheduler handles stopping
  }

  /**
   * Run a single RSS sync cycle
   */
  async run(): Promise<RssSyncResult> {
    if (this.isRunning) {
      console.log('[RssSync] Already running, skipping')
      return { indexersChecked: 0, releasesFound: 0, grabbed: 0, errors: ['Already running'] }
    }

    this.isRunning = true
    const result: RssSyncResult = {
      indexersChecked: 0,
      releasesFound: 0,
      grabbed: 0,
      errors: [],
    }

    try {
      console.log('[RssSync] Starting RSS sync...')

      // Get all enabled indexers that support RSS
      const indexers = await Indexer.query().where('enabled', true).where('supportsRss', true)

      if (indexers.length === 0) {
        console.log('[RssSync] No RSS-enabled indexers configured')
        return result
      }

      // Load wanted items once
      const wanted = [
        ...(await this.getWantedMovies()),
        ...(await this.getWantedEpisodes()),
        ...(await this.getWantedAlbums()),
        ...(await this.getWantedBooks()),
      ]

      if (wanted.length === 0) {
        console.log('[RssSync] No wanted items, skipping RSS sync')
        return result
      }

      console.log(
        `[RssSync] Checking ${indexers.length} indexers for ${wanted.length} wanted items`
      )

      // Read every feed before grabbing, so the best copy wins rather than the
      // one on whichever indexer happened to be asked first
      const releases: UnifiedSearchResult[] = []
      for (const indexer of indexers) {
        result.indexersChecked++

        try {
          const feed = await this.fetchRssFromIndexer(indexer)
          result.releasesFound += feed.length
          releases.push(
            ...feed.map((r) => ({
              id: r.guid,
              title: r.title,
              indexer: indexer.name,
              indexerId: indexer.id,
              size: r.size,
              publishDate: r.pubDate,
              downloadUrl: r.downloadUrl,
              protocol: 'usenet' as const,
              source: 'direct' as const,
            }))
          )
        } catch (error) {
          const msg = `Failed to fetch RSS from ${indexer.name}: ${error instanceof Error ? error.message : 'Unknown error'}`
          console.error(`[RssSync] ${msg}`)
          result.errors.push(msg)
        }
      }

      const available = await blacklistService.filterBlacklisted(releases)
      result.grabbed = await this.grabWanted(wanted, available, result.errors)

      console.log(
        `[RssSync] Complete: checked ${result.indexersChecked} indexers, found ${result.releasesFound} releases, grabbed ${result.grabbed}`
      )
    } finally {
      this.isRunning = false
    }

    return result
  }

  /**
   * Fetch RSS feed from a single indexer
   */
  private async fetchRssFromIndexer(indexer: Indexer): Promise<NewznabSearchResult[]> {
    const config: NewznabIndexerConfig = {
      id: indexer.id,
      name: indexer.name,
      url: indexer.settings.baseUrl || '',
      apiKey: indexer.settings.apiKey || '',
      categories: indexer.settings.categories || [],
      enabled: indexer.enabled,
    }

    // Fetch RSS with all relevant categories
    const allCategories = [
      ...MUSIC_CATEGORIES,
      ...MOVIE_CATEGORIES,
      ...TV_CATEGORIES,
      ...BOOK_CATEGORIES,
    ]

    const categories = config.categories.length > 0 ? config.categories : allCategories

    return newznabService.search(config, '', {
      categories,
      limit: 100,
    })
  }

  /**
   * Grab the best acceptable release for each wanted item. Same title and
   * quality checks as a search: being new in the feed does not make a cinema rip
   * worth having.
   */
  async grabWanted(
    wanted: WantedItem[],
    releases: UnifiedSearchResult[],
    errors: string[] = []
  ): Promise<number> {
    let grabbed = 0
    const taken = new Set<string>()

    for (const item of wanted) {
      // Yield to event loop periodically
      await new Promise((resolve) => setImmediate(resolve))

      const matching = releases.filter((r) => !taken.has(r.downloadUrl) && item.matches(r.title))
      if (matching.length === 0) continue

      try {
        const profile = await loadQualityProfile(item.qualityProfileId)
        const { release, reason } = await selectRelease(
          matching,
          item.mediaType,
          profile,
          item.originalLanguage
        )
        if (!release) {
          console.log(`[RssSync] Nothing acceptable for ${item.label}: ${reason}`)
          continue
        }

        console.log(`[RssSync] Matched: ${release.title} -> ${item.label}`)
        await downloadManager.grab({
          title: release.title,
          downloadUrl: release.downloadUrl,
          size: release.size,
          ...item.target,
          indexerId: release.indexerId,
          indexerName: release.indexer,
          guid: release.id,
        })
        taken.add(release.downloadUrl)
        grabbed++
        // Rate limit between grabs
        await new Promise((resolve) => setTimeout(resolve, 2000))
      } catch (error) {
        // Likely already downloading or has file
        if (isExpectedSkip(error)) continue
        const msg = `Failed to grab ${item.label}: ${error instanceof Error ? error.message : 'Unknown error'}`
        console.error(`[RssSync] ${msg}`)
        errors.push(msg)
      }
    }

    return grabbed
  }

  /**
   * Get wanted albums (requested but missing files)
   */
  private async getWantedAlbums(): Promise<WantedItem[]> {
    const albums = await Album.query().where('requested', true).preload('artist').preload('tracks')

    // Get albums with active downloads
    const activeDownloads = await Download.query()
      .whereNotNull('albumId')
      .whereIn('status', ['queued', 'downloading', 'paused', 'importing'])

    const withActiveDownloads = new Set(activeDownloads.map((d) => d.albumId))

    return albums
      .filter((album) => {
        if (withActiveDownloads.has(album.id)) return false
        const trackCount = album.tracks.length
        const fileCount = album.tracks.filter((t) => t.trackFileId !== null).length
        // Albums with zero tracks AND no MusicBrainz ID can never be satisfied
        // (we can't fetch tracks from MB) and would loop forever — skip them.
        if (trackCount === 0 && !album.musicbrainzReleaseGroupId) return false
        // Need at least one track defined to know what "complete" means.
        if (trackCount === 0) return false
        return fileCount < trackCount
      })
      .map((album) => ({
        label: `${album.artist?.name ?? ''} - ${album.title}`,
        mediaType: 'music',
        qualityProfileId: album.artist?.qualityProfileId ?? null,
        matches: (title) => isAlbumRelease(title, album.artist?.name, album.title),
        target: { albumId: album.id },
      }))
  }

  /**
   * Get wanted movies (requested but no file)
   */
  private async getWantedMovies(): Promise<WantedItem[]> {
    const movies = await Movie.query().where('requested', true).where('hasFile', false)

    const activeDownloads = await Download.query()
      .whereNotNull('movieId')
      .whereIn('status', ['queued', 'downloading', 'paused', 'importing'])

    const withActiveDownloads = new Set(activeDownloads.map((d) => d.movieId))

    return movies
      .filter((m) => !withActiveDownloads.has(m.id))
      .map((m) => ({
        label: m.title,
        mediaType: 'movies',
        qualityProfileId: m.qualityProfileId,
        originalLanguage: m.originalLanguage,
        matches: (title) => isWantedMovieRelease(title, m),
        target: { movieId: m.id },
      }))
  }

  /**
   * Get wanted episodes (requested but no file)
   */
  private async getWantedEpisodes(): Promise<WantedItem[]> {
    const episodes = await Episode.query()
      .where('requested', true)
      .where('hasFile', false)
      .preload('tvShow')
      .limit(50) // Limit to prevent excessive matching

    const activeDownloads = await Download.query()
      .whereNotNull('episodeId')
      .whereIn('status', ['queued', 'downloading', 'paused', 'importing'])

    const withActiveDownloads = new Set(activeDownloads.map((d) => d.episodeId))

    return episodes
      .filter((e) => !withActiveDownloads.has(e.id) && e.tvShow)
      .map((e) => ({
        label: `${e.tvShow.title} S${e.seasonNumber}E${e.episodeNumber}`,
        mediaType: 'tv',
        qualityProfileId: e.tvShow.qualityProfileId,
        originalLanguage: e.tvShow.originalLanguage,
        matches: (title) => isWantedEpisodeRelease(title, e),
        target: { tvShowId: e.tvShowId, episodeId: e.id },
      }))
  }

  /**
   * Get wanted books (requested but no file)
   */
  private async getWantedBooks(): Promise<WantedItem[]> {
    const books = await Book.query()
      .where('requested', true)
      .where('hasFile', false)
      .preload('author')

    const activeDownloads = await Download.query()
      .whereNotNull('bookId')
      .whereIn('status', ['queued', 'downloading', 'paused', 'importing'])

    const withActiveDownloads = new Set(activeDownloads.map((d) => d.bookId))

    return books
      .filter((b) => !withActiveDownloads.has(b.id))
      .map((b) => ({
        label: `${b.author?.name ?? ''} - ${b.title}`,
        mediaType: 'books',
        qualityProfileId: b.author?.qualityProfileId ?? null,
        matches: (title) => isBookRelease(title, b.author?.name, b.title),
        target: { bookId: b.id },
      }))
  }

  get running() {
    return this.isRunning
  }
}

export const rssSyncTask = new RssSyncTask()
