import logger from '@adonisjs/core/services/logger'
import DownloadClient from '#models/download_client'
import Download from '#models/download'
import Movie from '#models/movie'
import Episode from '#models/episode'
import Book from '#models/book'
import { sabnzbdService, type SabnzbdConfig } from './sabnzbd_service.js'
import { nzbgetService, type NzbgetConfig } from './nzbget_service.js'
import { qbittorrentService, type QBittorrentConfig } from './qbittorrent_service.js'
import { transmissionService, type TransmissionConfig } from './transmission_service.js'
import { delugeService, type DelugeConfig } from './deluge_service.js'
import { downloadImportService } from '#services/media/download_import_service'
import { movieImportService } from '#services/media/movie_import_service'
import { episodeImportService } from '#services/media/episode_import_service'
import { bookImportService } from '#services/media/book_import_service'
import { fileNamingService } from '#services/media/file_naming_service'
import { matchTitleToLibrary } from '#services/media/library_matcher'
import { blacklistService } from '#services/blacklist/blacklist_service'
import { historyService } from '#services/history/history_service'
import QualityProfile from '#models/quality_profile'
import { scoreRelease } from '#services/quality/quality_scorer'
import type { MediaType } from '#services/quality/quality_parser'
import { eventEmitter } from '#services/events/event_emitter'
import { DateTime } from 'luxon'
import { mapPath } from '#utils/host_mapping'
import { deriveMediaType } from '#utils/media_type'
import { isSameJob } from '#utils/sab_job_match'
import * as fs from 'node:fs/promises'
import * as path from 'node:path'

export interface DownloadRequest {
  title: string
  downloadUrl: string
  size?: number
  albumId?: string
  trackId?: string
  movieId?: string
  tvShowId?: string
  episodeId?: string
  bookId?: string
  releaseId?: string
  indexerId?: string
  indexerName?: string
  guid?: string
  downloadClientId?: number
  replaceExisting?: boolean
}

export interface QueueItem {
  id: string
  externalId: string | null
  title: string
  status: string
  progress: number
  size: number | null
  remaining: number | null
  eta: number | null
  albumId: string | null
  movieId: string | null
  tvShowId: string | null
  episodeId: string | null
  bookId: string | null
  artistId: string | null
  trackId?: string
  coverUrl?: string | null
  downloadClient: string
  startedAt: string | null
}

// How many times the same NZB guid may fail within 30 days before we stop
// re-grabbing it automatically. The blacklist normally catches this first; this
// is the backstop for failures the blacklist declines to act on.
const MAX_GUID_FAILURES = 3

// How long a grab whose result we never saw may sit unclaimed before we treat
// it as lost. Long enough for a slow client to surface the job in its queue,
// short enough that a genuinely lost grab is retried within one search cycle.
const UNCONFIRMED_GRAB_TTL_MINUTES = 30

// How long a completed job's folder may stay invisible before we call it
// missing. SABnzbd reports "Completed" while the folder is still settling on a
// network share, and one early look used to fail a finished download for good.
export const PATH_MISS_GRACE_MS = 5 * 60 * 1000

// How long an import may run before we treat its promise as hung and allow a
// fresh attempt. Imports remux multi-GB files onto a network share, so this is
// a backstop for real hangs, not a timeout: an import that is merely slow must
// never be run twice, because both attempts write the same output file.
export const IMPORT_HUNG_MS = 3 * 60 * 60 * 1000

/** Whether an import that started at `startedAt` has run past the hang backstop. */
export function isImportHung(startedAt: number | undefined, now: number): boolean {
  return startedAt !== undefined && now - startedAt >= IMPORT_HUNG_MS
}

/**
 * Decide what a failed path check means: still inside the grace window (wait
 * and look again next poll) or past it (the path is genuinely wrong).
 */
export function missingPathVerdict(
  firstMissAt: number | undefined,
  now: number
): { firstMissAt: number; fail: boolean } {
  const since = firstMissAt ?? now
  return { firstMissAt: since, fail: now - since >= PATH_MISS_GRACE_MS }
}

/**
 * The add request to the download client did not come back with an answer, so
 * whether the job is queued is unknown.
 *
 * This is not a failure. SABnzbd writes the job to disk before it replies, and
 * on network storage that outlives our HTTP timeout — the NZB is queued, we
 * just never heard so. Retrying on that signal is what put the same release in
 * the queue three times over.
 */
export class GrabResultUnknownError extends Error {
  constructor(message: string) {
    super(message)
    this.name = 'GrabResultUnknownError'
  }
}

/**
 * Whether an error leaves the outcome of a request open: the request may have
 * been carried out in full, and only the answer was lost. A rejection the
 * client actually sent us (an HTTP status, an error body) is not one of these.
 */
function isAmbiguousTransportError(error: unknown): boolean {
  if (!(error instanceof Error)) return false
  if (error.name === 'TimeoutError' || error.name === 'AbortError') return true
  return /timed out|timeout|socket hang up|network|fetch failed|ECONNRESET/i.test(error.message)
}

/**
 * Release titles become the NZB filename we hand the download client. Strip the
 * characters that are illegal in a filename or would let a title escape the
 * multipart form field.
 */
/**
 * Postgres unique_violation. Raised when a second row tries to take an external
 * id that another download row of the same client already holds.
 */
export function isUniqueViolation(error: unknown): boolean {
  return (error as { code?: string } | null)?.code === '23505'
}

function sanitizeNzbFilename(title: string): string {
  const cleaned = title.replace(/[/\\?%*:|"<>]/g, '_').trim()
  return (cleaned || 'download').slice(0, 200).replace(/\.+$/, '')
}

export class DownloadManager {
  // How long to wait for an indexer to hand us the NZB before giving up.
  private readonly NZB_FETCH_TIMEOUT = 30000

  // Track downloads currently being imported, with when each import started,
  // to prevent parallel imports
  private importsInFlight = new Map<string, number>()

  // Track import attempt counts to prevent infinite retries
  private importAttempts = new Map<string, number>()

  // When each completed download's path was first found missing, for the grace window
  private pathMissSince = new Map<string, number>()

  private static MAX_IMPORT_ATTEMPTS = 3

  // The refresh in progress, shared by every caller that asks for one meanwhile.
  // The UI poll, the manual refresh button and the download monitor each used to
  // guard only against themselves, so two refreshes could interleave.
  private refreshInFlight: Promise<void> | null = null

  /**
   * Check if a media item already has a file in the library
   * Returns true if file exists (and updates hasFile flag if needed), false otherwise
   */
  private async checkFileExistsInLibrary(request: DownloadRequest): Promise<boolean> {
    try {
      if (request.movieId) {
        return await this.checkMovieFileExists(request.movieId)
      }

      if (request.episodeId) {
        return await this.checkEpisodeFileExists(request.episodeId)
      }

      if (request.bookId) {
        return await this.checkBookFileExists(request.bookId)
      }

      // For albums/music, we don't have a simple single-file check
      return false
    } catch (error) {
      logger.error({ err: error }, 'DownloadManager: Error checking if file exists in library')
      return false
    }
  }

  /**
   * Check if a movie file already exists in the library
   */
  private async checkMovieFileExists(movieId: string): Promise<boolean> {
    const movie = await Movie.query().where('id', movieId).preload('rootFolder').first()

    if (!movie || !movie.rootFolder) {
      return false
    }

    // Generate expected folder path
    const folderName = await fileNamingService.getMovieFolderName({ movie })
    const expectedFolderPath = path.join(movie.rootFolder.path, folderName)

    // Check if folder exists and contains a video file
    try {
      const files = await fs.readdir(expectedFolderPath)
      const videoExtensions = fileNamingService.getSupportedVideoExtensions()

      for (const file of files) {
        const ext = path.extname(file).toLowerCase()
        if (videoExtensions.includes(ext)) {
          logger.info(
            { movie: movie.title, path: path.join(expectedFolderPath, file) },
            'DownloadManager: Movie file already exists'
          )

          // Update hasFile flag if not already set
          if (!movie.hasFile) {
            movie.hasFile = true
            movie.requested = false
            await movie.save()
            logger.info({ movie: movie.title }, 'DownloadManager: Updated movie hasFile=true')
          }

          return true
        }
      }
    } catch {
      // Folder doesn't exist, which is fine
    }

    return false
  }

  /**
   * Check if an episode file already exists in the library
   */
  private async checkEpisodeFileExists(episodeId: string): Promise<boolean> {
    const episode = await Episode.query()
      .where('id', episodeId)
      .preload('tvShow', (query) => query.preload('rootFolder'))
      .first()

    if (!episode || !episode.tvShow || !episode.tvShow.rootFolder) {
      return false
    }

    // Generate expected folder path
    const showFolder = await fileNamingService.getTvShowFolderName({ tvShow: episode.tvShow })
    const seasonFolder = await fileNamingService.getSeasonFolderName(episode.seasonNumber)
    const expectedFolderPath = path.join(episode.tvShow.rootFolder.path, showFolder, seasonFolder)

    // Generate expected filename pattern
    const episodeFileName = await fileNamingService.getEpisodeFileName({
      episode,
      tvShow: episode.tvShow,
    })

    // Check if folder exists and contains a matching episode file
    try {
      const files = await fs.readdir(expectedFolderPath)
      const videoExtensions = fileNamingService.getSupportedVideoExtensions()

      for (const file of files) {
        const ext = path.extname(file).toLowerCase()
        const nameWithoutExt = path.basename(file, ext)

        // Check if it's a video file and matches the expected episode pattern
        if (videoExtensions.includes(ext)) {
          // Match by expected name or by S##E## pattern
          const seasonNum = String(episode.seasonNumber).padStart(2, '0')
          const episodeNum = String(episode.episodeNumber).padStart(2, '0')
          const episodePattern = `S${seasonNum}E${episodeNum}`

          if (
            nameWithoutExt === episodeFileName ||
            nameWithoutExt.toUpperCase().includes(episodePattern)
          ) {
            logger.info(
              { episode: `S${seasonNum}E${episodeNum}`, path: path.join(expectedFolderPath, file) },
              'DownloadManager: Episode file already exists'
            )

            // Update hasFile flag if not already set
            if (!episode.hasFile) {
              episode.hasFile = true
              episode.requested = false
              await episode.save()
              logger.info(
                { episode: `S${seasonNum}E${episodeNum}` },
                'DownloadManager: Updated episode hasFile=true'
              )
            }

            return true
          }
        }
      }
    } catch {
      // Folder doesn't exist, which is fine
    }

    return false
  }

  /**
   * Check if a book file already exists in the library
   */
  private async checkBookFileExists(bookId: string): Promise<boolean> {
    const book = await Book.query()
      .where('id', bookId)
      .preload('author', (query) => query.preload('rootFolder'))
      .first()

    if (!book || !book.author || !book.author.rootFolder) {
      return false
    }

    // Generate expected folder path (author folder)
    const authorFolder = await fileNamingService.getAuthorFolderName({ author: book.author })
    const expectedFolderPath = path.join(book.author.rootFolder.path, authorFolder)

    // Generate expected filename
    const bookFileName = await fileNamingService.getBookFileName({ book, author: book.author })

    // Check if folder exists and contains a matching book file
    try {
      const files = await fs.readdir(expectedFolderPath)
      const bookExtensions = fileNamingService.getSupportedBookExtensions()

      for (const file of files) {
        const ext = path.extname(file).toLowerCase()
        const nameWithoutExt = path.basename(file, ext)

        if (bookExtensions.includes(ext) && nameWithoutExt === bookFileName) {
          logger.info(
            { book: book.title, path: path.join(expectedFolderPath, file) },
            'DownloadManager: Book file already exists'
          )

          // Update hasFile flag if not already set
          if (!book.hasFile) {
            book.hasFile = true
            book.requested = false
            await book.save()
            logger.info({ book: book.title }, 'DownloadManager: Updated book hasFile=true')
          }

          return true
        }
      }
    } catch {
      // Folder doesn't exist, which is fine
    }

    return false
  }

  /**
   * Check the actual download client queue for existing downloads of the same media item.
   * Blocks the grab unless upgrades are allowed and the new release is better quality.
   */
  private async checkClientQueueForDuplicates(
    client: DownloadClient,
    request: DownloadRequest
  ): Promise<void> {
    if (client.type !== 'sabnzbd') return

    const config: SabnzbdConfig = {
      host: client.settings.host || 'localhost',
      port: client.settings.port || 8080,
      apiKey: client.settings.apiKey || '',
      useSsl: client.settings.useSsl || false,
    }

    let sabQueue: Awaited<ReturnType<typeof sabnzbdService.getQueue>>
    try {
      sabQueue = await sabnzbdService.getQueue(config)
    } catch (error) {
      logger.warn(
        { err: error },
        'DownloadManager: Failed to check download client queue for duplicates, proceeding anyway'
      )
      return
    }

    if (sabQueue.slots.length === 0) return

    // Build a set of SABnzbd nzo_ids currently in the queue
    const sabNzoIds = new Set(sabQueue.slots.map((s) => s.nzo_id))

    // Find DB downloads for the same media item that are still in SABnzbd's queue
    const mediaKey = request.episodeId
      ? { column: 'episodeId', value: request.episodeId }
      : request.movieId
        ? { column: 'movieId', value: request.movieId }
        : request.albumId
          ? { column: 'albumId', value: request.albumId }
          : request.bookId
            ? { column: 'bookId', value: request.bookId }
            : null

    if (!mediaKey) return

    const existingDownloads = await Download.query()
      .where(mediaKey.column, mediaKey.value)
      .where('downloadClientId', client.id)
      .whereNotNull('externalId')
      .whereIn('status', ['queued', 'downloading', 'paused'])

    // Check if any of these are actually still in SABnzbd's queue
    const inClientQueue = existingDownloads.filter(
      (d) =>
        d.externalId &&
        sabNzoIds.has(d.externalId) &&
        (!request.albumId ||
          !request.trackId ||
          !d.nzbInfo?.trackId ||
          d.nzbInfo.trackId === request.trackId)
    )

    if (inClientQueue.length === 0) return

    // There's already a download for this media item in the client queue.
    // Only allow if upgrades are enabled and the new release is better quality.
    const profile = await this.getQualityProfileForMedia(request)

    if (!profile || !profile.upgradeAllowed) {
      logger.info(
        {
          title: request.title,
          existing: inClientQueue[0].title,
          upgradeAllowed: profile?.upgradeAllowed ?? false,
        },
        'DownloadManager: Blocking duplicate - same media already in download client queue'
      )
      throw new Error('Already in download client queue')
    }

    // Upgrades are allowed — check if new release is actually better
    const mediaType: MediaType = request.movieId
      ? 'movies'
      : request.episodeId
        ? 'tv'
        : request.bookId
          ? 'books'
          : 'music'

    const newScore = scoreRelease(request.title, mediaType, profile.items, profile.cutoff)
    const initialScore = scoreRelease(
      inClientQueue[0].title,
      mediaType,
      profile.items,
      profile.cutoff
    )
    const bestExisting = inClientQueue.reduce((best, dl) => {
      const score = scoreRelease(dl.title, mediaType, profile.items, profile.cutoff)
      return score.score > best.score ? score : best
    }, initialScore)

    if (!newScore.allowed || newScore.score <= bestExisting.score) {
      logger.info(
        {
          title: request.title,
          newScore: newScore.score,
          existingScore: bestExisting.score,
        },
        'DownloadManager: Blocking duplicate - new release is not a quality upgrade'
      )
      throw new Error('Already in download client queue')
    }

    logger.info(
      {
        title: request.title,
        newScore: newScore.score,
        existingScore: bestExisting.score,
      },
      'DownloadManager: Allowing upgrade over existing download in client queue'
    )
  }

  /**
   * Get the quality profile for a media item from a download request.
   */
  private async getQualityProfileForMedia(
    request: DownloadRequest
  ): Promise<QualityProfile | null> {
    if (request.movieId) {
      const movie = await Movie.query()
        .where('id', request.movieId)
        .preload('qualityProfile')
        .first()
      return movie?.qualityProfile ?? null
    }

    if (request.episodeId) {
      const episode = await Episode.query()
        .where('id', request.episodeId)
        .preload('tvShow', (q) => q.preload('qualityProfile'))
        .first()
      return episode?.tvShow?.qualityProfile ?? null
    }

    if (request.albumId) {
      // Albums get quality profile through their artist
      const albumModule = await import('#models/album')
      const AlbumModel = albumModule.default
      const album = await AlbumModel.query()
        .where('id', request.albumId)
        .preload('artist', (q) => q.preload('qualityProfile'))
        .first()
      return album?.artist?.qualityProfile ?? null
    }

    if (request.bookId) {
      const book = await Book.query()
        .where('id', request.bookId)
        .preload('author', (q) => q.preload('qualityProfile'))
        .first()
      return book?.author?.qualityProfile ?? null
    }

    return null
  }

  /**
   * Send a release to the download client
   */
  async grab(request: DownloadRequest): Promise<Download> {
    // Only run duplicate/hasFile checks when downloading for a specific media item.
    // Direct downloads (no media ID) skip these checks since there's no media item to deduplicate against.
    const hasMediaId = request.episodeId || request.movieId || request.albumId || request.bookId

    if (hasMediaId) {
      // Check for existing active downloads for the same media item
      // This prevents duplicate downloads when multiple search tasks run concurrently
      const existingDownloadQuery = Download.query().whereIn('status', [
        'queued',
        'downloading',
        'paused',
        'importing',
      ])

      if (request.episodeId) {
        existingDownloadQuery.where('episodeId', request.episodeId)
      } else if (request.movieId) {
        existingDownloadQuery.where('movieId', request.movieId)
      } else if (request.albumId) {
        existingDownloadQuery.where('albumId', request.albumId)
        if (request.trackId)
          existingDownloadQuery.whereRaw(
            "(nzb_info->>'trackId' is null or nzb_info->>'trackId' = ?)",
            [request.trackId]
          )
      } else if (request.bookId) {
        existingDownloadQuery.where('bookId', request.bookId)
      }

      const existingDownload = await existingDownloadQuery.first()
      if (existingDownload) {
        logger.info(
          { title: request.title, existingId: existingDownload.id },
          'DownloadManager: Skipping duplicate download'
        )
        return existingDownload
      }

      // Check for recently completed downloads (within 7 days) to prevent duplicate downloads
      // of the same media item. A media item that completed recently should not be re-grabbed
      // automatically — if it's truly missing, manual search is the right escape hatch.
      //
      // A replace request IS that escape hatch: the user looked at what the last
      // download produced and asked for a different copy. Blocking it here is
      // what forced people to delete the item and re-add it.
      if (!request.replaceExisting) {
        const recentlyCompletedQuery = Download.query()
          .where('status', 'completed')
          .where('completedAt', '>=', DateTime.now().minus({ days: 7 }).toSQL())

        if (request.episodeId) {
          recentlyCompletedQuery.where('episodeId', request.episodeId)
        } else if (request.movieId) {
          recentlyCompletedQuery.where('movieId', request.movieId)
        } else if (request.albumId) {
          recentlyCompletedQuery.where('albumId', request.albumId)
          if (request.trackId)
            recentlyCompletedQuery.whereRaw("nzb_info->>'trackId' = ?", [request.trackId])
          else recentlyCompletedQuery.whereRaw("nzb_info->>'trackId' is null")
        } else if (request.bookId) {
          recentlyCompletedQuery.where('bookId', request.bookId)
        }

        const recentlyCompleted = await recentlyCompletedQuery.first()
        if (recentlyCompleted) {
          logger.info(
            { title: request.title, completedId: recentlyCompleted.id },
            'DownloadManager: Skipping recently completed download'
          )
          throw new Error(
            'A download for this item completed recently. Use manual search to re-grab if needed.'
          )
        }
      }
    }

    // Dedup by NZB GUID across all history: same release should never be re-grabbed
    // automatically regardless of media id. Stops indexer feeds from cycling the same
    // posts when the prior import didn't flip the wanted flag (e.g. trackCount=0).
    //
    // Deliberately outside the hasMediaId block above: grabs with no media id are
    // exactly the ones the per-item guards cannot catch, and they cycled just as hard.
    if (request.guid && !request.replaceExisting) {
      const sameGuid = await Download.query()
        .whereRaw("nzb_info->>'guid' = ?", [request.guid])
        .whereIn('status', ['queued', 'downloading', 'paused', 'importing', 'completed'])
        .first()
      if (sameGuid) {
        logger.info(
          { title: request.title, guid: request.guid, existingId: sameGuid.id },
          'DownloadManager: Skipping — NZB guid already seen'
        )
        throw new Error('This release has already been downloaded.')
      }

      // 'failed' is intentionally absent from the status list above: a release that
      // failed once may be worth one more try. What is never worth doing is trying
      // the same broken release forever, which is what an unbounded retry produced
      // (a single guid accumulated 850+ failed rows). Cap it instead.
      const recentFailures = await Download.query()
        .whereRaw("nzb_info->>'guid' = ?", [request.guid])
        .where('status', 'failed')
        .where('createdAt', '>=', DateTime.now().minus({ days: 30 }).toSQL())
        .count('* as total')

      const failureCount = Number(recentFailures[0]?.$extras?.total ?? 0)
      if (failureCount >= MAX_GUID_FAILURES) {
        logger.info(
          { title: request.title, guid: request.guid, failureCount },
          'DownloadManager: Skipping — release has failed repeatedly'
        )
        throw new Error('This release has failed repeatedly; skipping.')
      }
    }

    // Check hasFile flag directly on the media item as a safety net.
    // Skipped when replaceExisting is set (manual grab where the user explicitly
    // chose to overwrite the existing file).
    if (!request.replaceExisting) {
      if (request.episodeId) {
        const episode = await Episode.find(request.episodeId)
        if (episode?.hasFile) {
          logger.info(
            { title: request.title },
            'DownloadManager: Skipping download, episode already has file'
          )
          throw new Error('Episode already has a file')
        }
      } else if (request.movieId) {
        const movie = await Movie.find(request.movieId)
        if (movie?.hasFile) {
          logger.info(
            { title: request.title },
            'DownloadManager: Skipping download, movie already has file'
          )
          throw new Error('Movie already has a file')
        }
      } else if (request.bookId) {
        const book = await Book.find(request.bookId)
        if (book?.hasFile) {
          logger.info(
            { title: request.title },
            'DownloadManager: Skipping download, book already has file'
          )
          throw new Error('Book already has a file')
        }
      }

      // Check if file already exists in the library (based on expected path from naming settings)
      const fileAlreadyExists = await this.checkFileExistsInLibrary(request)
      if (fileAlreadyExists) {
        logger.info(
          { title: request.title },
          'DownloadManager: Skipping download, file already exists in library'
        )
        throw new Error('File already exists in library')
      }
    }

    // Get download client — use override if specified, otherwise pick by priority
    let client: DownloadClient | null = null
    if (request.downloadClientId) {
      client = await DownloadClient.query()
        .where('id', request.downloadClientId)
        .where('enabled', true)
        .first()
      if (!client) {
        throw new Error('Selected download client not found or is disabled')
      }
    } else {
      client = await DownloadClient.query()
        .where('enabled', true)
        .orderBy('priority', 'asc')
        .first()
    }

    if (!client) {
      throw new Error('No enabled download client configured')
    }

    // Check the actual download client queue for duplicates for the same media item.
    // Only allow through if upgrade is enabled on the quality profile AND the new release is better.
    await this.checkClientQueueForDuplicates(client, request)

    // Create download record
    const download = await Download.create({
      downloadClientId: client.id,
      title: request.title,
      status: 'queued',
      progress: 0,
      sizeBytes: request.size || null,
      mediaType: deriveMediaType(request),
      albumId: request.albumId || null,
      movieId: request.movieId || null,
      tvShowId: request.tvShowId || null,
      episodeId: request.episodeId || null,
      bookId: request.bookId || null,
      releaseId: request.releaseId || null,
      // Prowlarr returns numeric IDs. Only local indexers have a UUID foreign key.
      indexerId: request.indexerId && !/^\d+$/.test(request.indexerId) ? request.indexerId : null,
      nzbInfo: {
        ...(request.trackId && { trackId: request.trackId }),
        guid: request.guid,
        title: request.title,
        downloadUrl: request.downloadUrl,
        size: request.size,
        indexer: request.indexerName,
        ...(request.replaceExisting ? { replaceExisting: true } : {}),
      },
      startedAt: DateTime.now(),
    })

    try {
      // Send to download client
      const externalId = await this.sendToClient(client, request)
      await this.confirmGrab(download, client.id, externalId)

      await historyService.recordForDownload(download, 'grabbed', {
        data: { downloadClient: client.name, externalId },
      })

      // Emit grab event
      const mediaType = request.movieId
        ? 'movies'
        : request.episodeId || request.tvShowId
          ? 'tv'
          : request.bookId
            ? 'books'
            : 'music'
      eventEmitter
        .emitGrab({
          media: {
            id: request.movieId || request.episodeId || request.bookId || request.albumId || '',
            title: request.title,
            mediaType,
          },
          release: {
            title: request.title,
            indexer: request.indexerName || 'unknown',
            size: request.size,
            protocol: client.type === 'sabnzbd' || client.type === 'nzbget' ? 'usenet' : 'torrent',
            guid: request.guid,
          },
          downloadClient: client.name,
          downloadId: externalId,
        })
        .catch((err) => logger.error({ err }, 'DownloadManager: Failed to emit grab event'))

      return download
    } catch (error) {
      // An add we never got an answer to is not a failed grab. Park the row
      // instead: it keeps the media item's slot, so nothing grabs the same
      // release again while the job may already be queued, and the next queue
      // refresh either adopts the job or expires the row.
      if (error instanceof GrabResultUnknownError) {
        download.status = 'queued'
        download.errorMessage = error.message
        await download.save()
        logger.warn(
          { title: request.title, downloadId: download.id },
          'DownloadManager: Grab unconfirmed, waiting for the client to show the job'
        )
        throw error
      }

      // Now that we fetch the NZB ourselves, this catch sees real indexer
      // problems (404, 403, grab limit, non-NZB body). Route them through the
      // shared failure path so a dead release is blacklisted and an alternative
      // is tried, instead of being re-selected on the next cycle.
      await this.failDownload(
        download,
        error instanceof Error ? error.message : 'Failed to send to download client'
      ).catch((failError) =>
        logger.error({ err: failError }, 'DownloadManager: Failed to record grab failure')
      )
      throw error
    }
  }

  /**
   * Fetch the NZB from the indexer ourselves rather than handing the client a URL.
   *
   * Delegating the fetch (SABnzbd's mode=addurl) makes the *download client* responsible
   * for reaching the indexer. That fails whenever the client sits in a different network
   * namespace than us — the common VPN-sidecar setup — and all we get back is an opaque
   * "URL Fetching failed" in the client's own history, attributed to nothing.
   *
   * Fetching here also lets us tell an indexer problem (dead API key, grab limit reached,
   * HTML error page) apart from a real usenet failure, and works identically whether
   * Hamster runs on the host via `npm run dev` or inside the compose network — indexer
   * URLs are public hostnames, so no SERVICE_HOST_MAP translation applies.
   */
  private async fetchNzb(request: DownloadRequest): Promise<Buffer> {
    let response: Response
    try {
      response = await fetch(request.downloadUrl, {
        redirect: 'follow',
        signal: AbortSignal.timeout(this.NZB_FETCH_TIMEOUT),
      })
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error)
      throw new Error(
        `Could not reach indexer ${request.indexerName || 'unknown'} to fetch the NZB: ${reason}`
      )
    }

    if (!response.ok) {
      throw new Error(
        `Indexer ${request.indexerName || 'unknown'} returned HTTP ${response.status} for the NZB`
      )
    }

    const body = Buffer.from(await response.arrayBuffer())

    // Indexers signal grab limits and auth failures with a 200 and an HTML or
    // newznab <error> body. Without this check we would hand the client a file
    // that is not an NZB and get a misleading download failure much later.
    const head = body.subarray(0, 512).toString('utf8')
    if (!/<\?xml|<nzb/i.test(head)) {
      throw new Error(
        `Indexer ${request.indexerName || 'unknown'} did not return an NZB ` +
          `(content-type ${response.headers.get('content-type') || 'unknown'}): ` +
          head.replace(/\s+/g, ' ').trim().slice(0, 200)
      )
    }

    return body
  }

  /**
   * Send download to client (NZB or torrent)
   */
  private async sendToClient(client: DownloadClient, request: DownloadRequest): Promise<string> {
    switch (client.type) {
      case 'sabnzbd': {
        const config: SabnzbdConfig = {
          host: client.settings.host || 'localhost',
          port: client.settings.port || 8080,
          apiKey: client.settings.apiKey || '',
          useSsl: client.settings.useSsl || false,
          category: client.settings.category,
        }

        const nzb = await this.fetchNzb(request)

        try {
          const result = await sabnzbdService.addFromFile(
            config,
            nzb,
            `${sanitizeNzbFilename(request.title)}.nzb`,
            { category: client.settings.category }
          )

          return result.nzo_ids[0]
        } catch (error) {
          if (!isAmbiguousTransportError(error)) throw error

          // The upload very likely landed — SABnzbd queues the job before it
          // answers. Look for it under the name we sent rather than sending it
          // a second time.
          const reason = error instanceof Error ? error.message : String(error)
          const found = await this.findSabJobByName(config, client.id, request.title)

          if (found.nzoId) {
            logger.warn(
              { title: request.title, nzoId: found.nzoId, reason },
              'DownloadManager: Add timed out but the job is in the client, adopting it'
            )
            return found.nzoId
          }

          if (found.claimed) {
            throw new Error('Already in download client queue')
          }

          throw new GrabResultUnknownError(
            `The download client did not answer the add request (${reason}). ` +
              `The release may still have been queued.`
          )
        }
      }

      case 'nzbget': {
        const config: NzbgetConfig = {
          host: client.settings.host || 'localhost',
          port: client.settings.port || 6789,
          username: client.settings.username,
          password: client.settings.password,
          useSsl: client.settings.useSsl || false,
          category: client.settings.category,
        }

        const nzb = await this.fetchNzb(request)
        const nzbId = await nzbgetService.addFromFile(
          config,
          nzb,
          `${sanitizeNzbFilename(request.title)}.nzb`,
          { category: client.settings.category }
        )

        return String(nzbId)
      }

      case 'qbittorrent': {
        const config: QBittorrentConfig = {
          host: client.settings.host || 'localhost',
          port: client.settings.port || 8080,
          username: client.settings.username,
          password: client.settings.password,
          useSsl: client.settings.useSsl || false,
          category: client.settings.category,
        }

        // qBittorrent doesn't return the hash directly when adding
        // We need to add and then find it by name
        await qbittorrentService.addTorrent(config, request.downloadUrl, {
          category: client.settings.category,
          savePath: client.settings.downloadDirectory,
          paused: client.settings.addPaused,
          rename: request.title,
        })

        // Wait a moment for the torrent to be added, then find it
        await new Promise((resolve) => setTimeout(resolve, 1000))
        const torrents = await qbittorrentService.getTorrents(config)
        const added = torrents.find(
          (t) => t.name === request.title || t.name.includes(request.title.substring(0, 50))
        )

        if (added) {
          return added.hash
        }

        // Return a placeholder - we'll find it during queue refresh
        return `qbt_${Date.now()}`
      }

      case 'transmission': {
        const config: TransmissionConfig = {
          host: client.settings.host || 'localhost',
          port: client.settings.port || 9091,
          username: client.settings.username,
          password: client.settings.password,
          useSsl: client.settings.useSsl || false,
          urlBase: client.settings.urlBase,
        }

        const result = await transmissionService.addTorrent(config, request.downloadUrl, {
          downloadDir: client.settings.downloadDirectory,
          paused: client.settings.addPaused,
        })

        return result.hashString
      }

      case 'deluge': {
        const config: DelugeConfig = {
          host: client.settings.host || 'localhost',
          port: client.settings.port || 8112,
          password: client.settings.password || '',
          useSsl: client.settings.useSsl || false,
        }

        return delugeService.addTorrent(config, request.downloadUrl, {
          downloadPath: client.settings.downloadDirectory,
          addPaused: client.settings.addPaused,
        })
      }

      default:
        throw new Error(`Unsupported download client type: ${client.type}`)
    }
  }

  /**
   * Look for a job in SABnzbd carrying the name we uploaded.
   *
   * Used when an add request left us without an answer: the job is usually
   * sitting in the queue already, and adopting it is the difference between
   * one download and two.
   */
  private async findSabJobByName(
    config: SabnzbdConfig,
    clientId: DownloadClient['id'],
    releaseTitle: string
  ): Promise<{ nzoId: string | null; claimed: boolean }> {
    const candidates: Array<{ nzoId: string; name: string }> = []

    try {
      const queue = await sabnzbdService.getQueue(config)
      candidates.push(...queue.slots.map((slot) => ({ nzoId: slot.nzo_id, name: slot.filename })))
    } catch (error) {
      logger.warn(
        { err: error },
        'DownloadManager: Could not read the client queue to confirm a grab'
      )
    }

    try {
      const history = await sabnzbdService.getHistory(config, 50)
      candidates.push(...history.slots.map((slot) => ({ nzoId: slot.nzo_id, name: slot.name })))
    } catch (error) {
      logger.warn(
        { err: error },
        'DownloadManager: Could not read the client history to confirm a grab'
      )
    }

    const matching = candidates.filter((candidate) => isSameJob(candidate.name, releaseTitle))
    if (matching.length === 0) return { nzoId: null, claimed: false }

    const tracked = await Download.query()
      .where('downloadClientId', clientId)
      .whereIn(
        'externalId',
        matching.map((match) => match.nzoId)
      )
    const claimedIds = new Set(tracked.map((download) => download.externalId))

    const free = matching.find((match) => !claimedIds.has(match.nzoId))
    return { nzoId: free?.nzoId ?? null, claimed: !free }
  }

  /**
   * The row already holding this external id, read fresh from the database.
   *
   * The refresh works from a snapshot taken before it talks to the client. A grab
   * that is confirmed while the refresh runs is missing from that snapshot, and
   * it no longer counts as unconfirmed either, so without this lookup the job
   * looked untracked and got a second row. Only one of the two was ever updated;
   * the other sat in "downloading" for good.
   */
  private async findTrackedDownload(
    clientId: DownloadClient['id'],
    externalId: string
  ): Promise<Download | null> {
    return Download.query()
      .where('downloadClientId', clientId)
      .where('externalId', externalId)
      .first()
  }

  /**
   * Record the client's id for a grab we just sent.
   *
   * If a refresh got to the job first and could not tie it to this grab, it made
   * an untracked row for it. That row has nothing a grab row lacks, so it goes
   * and the grab row takes the id.
   */
  private async confirmGrab(
    download: Download,
    clientId: DownloadClient['id'],
    externalId: string
  ): Promise<void> {
    download.externalId = externalId
    download.status = 'downloading'
    try {
      await download.save()
    } catch (error) {
      if (!isUniqueViolation(error)) throw error

      const untracked = await Download.query()
        .where('downloadClientId', clientId)
        .where('externalId', externalId)
        .whereNot('id', download.id)
        .whereRaw("coalesce(nzb_info->>'guid', '') = ''")
      if (untracked.length === 0) throw error

      logger.info(
        { title: download.title, externalId },
        'DownloadManager: Replacing the untracked row a refresh made for this grab'
      )
      for (const row of untracked) await row.delete()
      await download.save()
    }
  }

  /**
   * A download row whose grab we sent but never had confirmed, waiting for the
   * job of that name to appear in the client.
   */
  private async findUnconfirmedGrab(
    clientId: DownloadClient['id'],
    jobName: string
  ): Promise<Download | null> {
    const parked = await Download.query()
      .where('downloadClientId', clientId)
      .whereNull('externalId')
      .whereIn('status', ['queued', 'downloading'])
      .where('createdAt', '>=', DateTime.now().minus({ hours: 6 }).toSQL())

    return parked.find((download) => isSameJob(jobName, download.title)) ?? null
  }

  /**
   * Fail the grabs the client never owned up to. Until this runs they hold the
   * media item's slot, which is the point — nothing re-grabs it while the job
   * might still be queued. Once the window passes, the grab really is lost and
   * searching again is the right move.
   */
  private async expireUnconfirmedGrabs(clientId: DownloadClient['id']): Promise<void> {
    const expired = await Download.query()
      .where('downloadClientId', clientId)
      .whereNull('externalId')
      .whereIn('status', ['queued', 'downloading'])
      .where(
        'createdAt',
        '<',
        DateTime.now().minus({ minutes: UNCONFIRMED_GRAB_TTL_MINUTES }).toSQL()
      )

    for (const download of expired) {
      logger.warn(
        { title: download.title },
        'DownloadManager: Grab never showed up in the client, giving up on it'
      )
      await this.failDownload(download, 'The download client never confirmed this grab')
    }
  }

  /**
   * Get active queue
   */
  async getQueue(): Promise<QueueItem[]> {
    const downloads = await Download.query()
      .whereIn('status', ['queued', 'downloading', 'paused'])
      .preload('downloadClient')
      .preload('album')
      .preload('book')
      .orderBy('createdAt', 'asc')

    return downloads.map((d) => ({
      id: d.id,
      externalId: d.externalId,
      title: d.title,
      status: d.status,
      progress: d.progress,
      size: d.sizeBytes,
      remaining: d.remainingBytes,
      eta: d.etaSeconds,
      albumId: d.albumId,
      movieId: d.movieId,
      tvShowId: d.tvShowId,
      episodeId: d.episodeId,
      bookId: d.bookId,
      artistId: d.album?.artistId ?? null,
      trackId: d.nzbInfo?.trackId,
      coverUrl: d.album?.imageUrl ?? d.book?.coverUrl ?? null,
      downloadClient: d.downloadClient?.name || 'Unknown',
      startedAt: d.startedAt?.toISO() || null,
    }))
  }

  /**
   * Refresh queue status from download clients
   */
  async refreshQueue(): Promise<void> {
    if (!this.refreshInFlight) {
      this.refreshInFlight = this.refreshAllClients().finally(() => {
        this.refreshInFlight = null
      })
    }
    return this.refreshInFlight
  }

  private async refreshAllClients(): Promise<void> {
    const clients = await DownloadClient.query().where('enabled', true)

    for (const client of clients) {
      try {
        await this.refreshClientQueue(client)
      } catch (error) {
        logger.error(
          { client: client.name, err: error },
          'DownloadManager: Failed to refresh queue'
        )
      }
    }
  }

  /**
   * Refresh queue from a specific client
   */
  private async refreshClientQueue(client: DownloadClient): Promise<void> {
    switch (client.type) {
      case 'sabnzbd': {
        const config: SabnzbdConfig = {
          host: client.settings.host || 'localhost',
          port: client.settings.port || 8080,
          apiKey: client.settings.apiKey || '',
          useSsl: client.settings.useSsl || false,
        }

        // Load all downloads for this client at once to avoid N+1 queries
        const allDownloads = await Download.query().where('downloadClientId', client.id)
        const downloadsByExternalId = new Map<string, Download>()
        for (const dl of allDownloads) {
          if (dl.externalId) {
            downloadsByExternalId.set(dl.externalId, dl)
          }
        }

        const queue = await sabnzbdService.getQueue(config)

        // Track all external IDs found in SABnzbd (queue + history)
        const foundExternalIds = new Set<string>()

        // Update local downloads from queue
        for (const slot of queue.slots) {
          foundExternalIds.add(slot.nzo_id)

          let download =
            downloadsByExternalId.get(slot.nzo_id) ??
            (await this.findTrackedDownload(client.id, slot.nzo_id))

          if (download) {
            downloadsByExternalId.set(slot.nzo_id, download)
            download.progress = Number.parseFloat(slot.percentage)
            download.status = this.mapSabnzbdStatus(slot.status)
            download.remainingBytes = Math.floor(Number.parseFloat(slot.mbleft) * 1024 * 1024)
            download.etaSeconds = this.parseTimeLeft(slot.timeleft)
            await download.save()
          } else {
            // A grab of ours whose add request never came back: the job is here
            // after all, so give the row its external id rather than leaving it
            // parked and letting a second copy be grabbed later.
            const unconfirmed = await this.findUnconfirmedGrab(client.id, slot.filename)
            if (unconfirmed) {
              logger.info(
                { title: unconfirmed.title, nzoId: slot.nzo_id },
                'DownloadManager: Matched an unconfirmed grab to the job in the client'
              )
              unconfirmed.externalId = slot.nzo_id
              unconfirmed.errorMessage = null
              unconfirmed.progress = Number.parseFloat(slot.percentage)
              unconfirmed.status = this.mapSabnzbdStatus(slot.status)
              unconfirmed.remainingBytes = Math.floor(Number.parseFloat(slot.mbleft) * 1024 * 1024)
              unconfirmed.etaSeconds = this.parseTimeLeft(slot.timeleft)
              await unconfirmed.save()
              downloadsByExternalId.set(slot.nzo_id, unconfirmed)
              continue
            }

            // Create a tracking record for SABnzbd items not initiated by Hamster
            // so they appear in the queue UI
            logger.info(
              { nzoId: slot.nzo_id, filename: slot.filename },
              'DownloadManager: Found untracked SABnzbd queue item, creating record'
            )
            const match = await matchTitleToLibrary(slot.filename)
            const links = {
              movieId: match?.type === 'movie' ? match.id : null,
              tvShowId: match?.type === 'episode' ? match.tvShowId : null,
              episodeId: match?.type === 'episode' ? match.id : null,
              albumId: match?.type === 'album' ? match.id : null,
              bookId: match?.type === 'book' ? match.id : null,
            }
            try {
              download = await Download.create({
                downloadClientId: client.id,
                externalId: slot.nzo_id,
                title: slot.filename,
                status: this.mapSabnzbdStatus(slot.status),
                progress: Number.parseFloat(slot.percentage),
                sizeBytes: Math.floor(Number.parseFloat(slot.mb) * 1024 * 1024),
                remainingBytes: Math.floor(Number.parseFloat(slot.mbleft) * 1024 * 1024),
                etaSeconds: this.parseTimeLeft(slot.timeleft),
                mediaType: deriveMediaType(links),
                ...links,
              })
            } catch (error) {
              // A grab confirmed this job between our lookup and the insert. It is
              // tracked after all; the next refresh picks it up from its own row.
              if (!isUniqueViolation(error)) throw error
              logger.info(
                { nzoId: slot.nzo_id },
                'DownloadManager: Queue item was claimed by a grab meanwhile, not tracking it twice'
              )
              continue
            }
            downloadsByExternalId.set(slot.nzo_id, download)
          }
        }

        // Check history for completed downloads
        const history = await sabnzbdService.getHistory(config, 200)
        logger.debug({ count: history.slots.length }, 'DownloadManager: Checking SABnzbd history')

        for (const slot of history.slots) {
          foundExternalIds.add(slot.nzo_id)

          try {
            let download =
              downloadsByExternalId.get(slot.nzo_id) ??
              (await this.findTrackedDownload(client.id, slot.nzo_id))

            if (!download) {
              // Same rescue as in the queue loop: a grab we never had confirmed
              // can just as well finish before we next look at the client.
              const unconfirmed = await this.findUnconfirmedGrab(client.id, slot.name)
              if (unconfirmed) {
                logger.info(
                  { title: unconfirmed.title, nzoId: slot.nzo_id },
                  'DownloadManager: Matched an unconfirmed grab to a job in the client history'
                )
                unconfirmed.externalId = slot.nzo_id
                unconfirmed.errorMessage = null
                await unconfirmed.save()
                downloadsByExternalId.set(slot.nzo_id, unconfirmed)
                download = unconfirmed
              }
            }

            if (download) {
              logger.debug(
                {
                  title: download.title,
                  sabStatus: slot.status,
                  dbStatus: download.status,
                  outputPath: download.outputPath || 'none',
                },
                'DownloadManager: Found download in history'
              )
            }

            if (download && download.status !== 'completed' && download.status !== 'failed') {
              if (slot.status === 'Completed') {
                logger.info({ title: download.title }, 'DownloadManager: SABnzbd shows Completed')

                // Check if import is stuck (status is 'importing' for more than 2 minutes)
                const isStuck =
                  download.status === 'importing' &&
                  download.completedAt &&
                  download.completedAt < DateTime.now().minus({ minutes: 2 })

                // Check if already being imported or max retries exceeded
                let isInFlight = this.importsInFlight.has(download.id)
                const attempts = this.importAttempts.get(download.id) || 0
                const maxRetriesExceeded = attempts >= DownloadManager.MAX_IMPORT_ATTEMPTS

                if (maxRetriesExceeded && download.status === 'importing' && !isInFlight) {
                  logger.error(
                    { title: download.title, attempts },
                    'DownloadManager: Max import retries exceeded, marking as failed'
                  )
                  download.status = 'failed'
                  download.errorMessage = `Import failed after ${attempts} attempts`
                  await download.save()
                  this.importAttempts.delete(download.id)
                  this.importsInFlight.delete(download.id)
                  continue
                }

                // An import still in flight is left alone, however long it takes: a
                // retry would start a second remux writing the same output file. Only
                // past the hang backstop do we assume the promise is lost and let a
                // fresh attempt run.
                if (isInFlight && isImportHung(this.importsInFlight.get(download.id), Date.now())) {
                  logger.warn(
                    { title: download.title, attempts },
                    'DownloadManager: Clearing in-flight flag for an import that looks hung'
                  )
                  this.importsInFlight.delete(download.id)
                  isInFlight = false
                }

                // Trigger import if:
                // - outputPath not yet set (first detection), OR
                // - import is stuck (status='importing' for >2 min) with nothing running, OR
                // - status is 'importing' but no import is running (e.g. after server restart)
                // ...and never while an import is in flight
                const needsImport =
                  !download.outputPath ||
                  isStuck ||
                  (download.status === 'importing' && !isInFlight)
                const shouldTriggerImport = needsImport && !isInFlight
                logger.debug(
                  { shouldTriggerImport, isStuck, isInFlight, attempts, storagePath: slot.storage },
                  'DownloadManager: Import trigger check'
                )

                // Apply remote path mapping to get the local path
                let localPath = slot.storage
                if (client.settings?.remotePath && client.settings?.localPath) {
                  if (localPath.startsWith(client.settings.remotePath)) {
                    localPath = localPath.replace(
                      client.settings.remotePath,
                      client.settings.localPath
                    )
                  }
                }

                // Check if the path is accessible BEFORE triggering import
                // Use a short timeout to avoid blocking on unmounted network paths
                let pathAccessible = false
                let pathError = ''
                try {
                  await Promise.race([
                    fs.access(localPath),
                    new Promise((_, reject) =>
                      setTimeout(() => reject(new Error('Path check timeout')), 3000)
                    ),
                  ])
                  pathAccessible = true
                } catch (error) {
                  const isTimeout = error instanceof Error && error.message === 'Path check timeout'
                  if (isTimeout) {
                    pathError = `Download path not responding: "${localPath}". The network storage may not be mounted or is unresponsive.`
                  } else {
                    // Check if parent directory exists (also with timeout)
                    const parentDir = path.dirname(localPath)
                    try {
                      await Promise.race([
                        fs.access(parentDir),
                        new Promise((_, reject) =>
                          setTimeout(() => reject(new Error('timeout')), 2000)
                        ),
                      ])
                      pathError = `File not found: "${path.basename(localPath)}". The download folder exists but the file is missing.`
                    } catch {
                      // Parent directory doesn't exist either - likely a mount/path mapping issue
                      pathError = `Download path not accessible: "${localPath}". This usually means the network storage is not mounted or the Remote Path Mapping in Download Client settings is incorrect.`
                    }
                  }
                }

                // A folder that is not there yet is not a failure yet. Leave the
                // download untouched and look again next poll, until the grace
                // window runs out.
                if (pathAccessible) {
                  this.pathMissSince.delete(download.id)
                } else {
                  const verdict = missingPathVerdict(
                    this.pathMissSince.get(download.id),
                    Date.now()
                  )
                  if (!verdict.fail) {
                    this.pathMissSince.set(download.id, verdict.firstMissAt)
                    logger.warn(
                      { title: download.title, pathError },
                      'DownloadManager: Path not visible yet, checking again next poll'
                    )
                    continue
                  }
                  this.pathMissSince.delete(download.id)
                }

                // Mark as importing and save the output path
                download.status = 'importing'
                download.progress = 100
                if (!download.completedAt) {
                  download.completedAt = DateTime.now()
                }
                download.outputPath = slot.storage
                await download.save()

                // Emit download completed event
                const dlMediaType = download.movieId
                  ? 'movies'
                  : download.tvShowId || download.episodeId
                    ? 'tv'
                    : download.bookId
                      ? 'books'
                      : 'music'
                eventEmitter
                  .emitDownloadCompleted({
                    media: {
                      id:
                        download.movieId ||
                        download.episodeId ||
                        download.bookId ||
                        download.albumId ||
                        '',
                      title: download.title,
                      mediaType: dlMediaType,
                    },
                    release: {
                      title: download.title,
                      indexer: download.nzbInfo?.indexer || 'unknown',
                      size: download.sizeBytes ? Number(download.sizeBytes) : undefined,
                      protocol: 'usenet',
                    },
                    downloadClient: client.name,
                    downloadId: download.externalId || download.id,
                    outputPath: localPath,
                  })
                  .catch((err) =>
                    logger.error(
                      { err },
                      'DownloadManager: Failed to emit download completed event'
                    )
                  )

                // Past the grace window: fail with a clear error
                if (!pathAccessible) {
                  logger.error(
                    { title: download.title, pathError },
                    'DownloadManager: Path not accessible'
                  )
                  download.status = 'failed'
                  download.errorMessage = pathError
                  await download.save()
                  // Not failDownload: the release is fine and may well be on disk,
                  // so no blacklist and no alternative search. But say so in
                  // History — the folder scanner deletes this row when it retries,
                  // and without an entry the failure leaves no trace at all.
                  await historyService
                    .recordForDownload(download, 'import_failed', {
                      data: { error: pathError },
                    })
                    .catch((err: unknown) =>
                      logger.warn(
                        { err, title: download.title },
                        'DownloadManager: Failed to record path failure in history'
                      )
                    )
                  continue
                }

                // Trigger import in background
                if (shouldTriggerImport) {
                  const attempt = (this.importAttempts.get(download.id) || 0) + 1
                  this.importAttempts.set(download.id, attempt)
                  this.importsInFlight.set(download.id, Date.now())

                  logger.info(
                    { title: download.title, retry: isStuck, attempt },
                    'DownloadManager: Triggering import'
                  )
                  this.triggerImport(download)
                    .catch((error) => {
                      logger.error(
                        { downloadId: download.id, err: error },
                        'DownloadManager: Failed to import download'
                      )
                    })
                    .finally(() => {
                      this.importsInFlight.delete(download.id)
                    })
                } else {
                  logger.debug(
                    { title: download.title, isInFlight },
                    'DownloadManager: Import recently triggered or in-flight'
                  )
                }
              } else if (slot.status === 'Failed') {
                await this.failDownload(download, slot.fail_message || 'Download failed')
              } else {
                // Post-processing statuses (Extracting, Verifying, Repairing, Moving, Running)
                logger.debug(
                  { title: download.title, status: slot.status },
                  'DownloadManager: SABnzbd post-processing'
                )
                if (download.status !== 'importing') {
                  download.status = 'importing'
                  download.progress = 100
                  await download.save()
                }
              }
            }
          } catch (slotError) {
            logger.error(
              { nzoId: slot.nzo_id, err: slotError },
              'DownloadManager: Error processing SABnzbd history slot'
            )
          }
        }

        // Handle orphaned downloads that no longer exist in SABnzbd
        // These are downloads with an externalId that wasn't found in queue or history
        const orphanedDownloads = await Download.query()
          .where('downloadClientId', client.id)
          .whereNotNull('externalId')
          .whereIn('status', ['queued', 'downloading', 'paused'])

        for (const orphan of orphanedDownloads) {
          if (orphan.externalId && !foundExternalIds.has(orphan.externalId)) {
            // Before deleting, check if completed files exist on disk
            // (SABnzbd history may have rotated out but the files are still there)
            const hasMediaAssociation =
              orphan.movieId || orphan.episodeId || orphan.albumId || orphan.bookId
            let foundOnDisk = false

            // Whether we managed to read any of the candidate directories at all.
            // "Looked and found nothing" and "could not look" must not be treated
            // the same — see the delete guard below.
            let scannedAny = false

            if (hasMediaAssociation && client.settings?.localPath) {
              // The client reports paths in its own filesystem namespace; mapPath
              // translates them to ours. Without this the readdir below always
              // threw in local-dev mode and the rescue never found anything.
              const basePath = mapPath(client.settings.localPath)
              // Check common complete subdirectories and the base path itself
              const scanPaths = [
                path.join(basePath, 'complete'),
                path.join(basePath, 'completed'),
                basePath,
              ]

              for (const scanDir of scanPaths) {
                try {
                  const entries = await fs.readdir(scanDir)
                  scannedAny = true
                  // Match by download title (SABnzbd uses the NZB name as folder name)
                  const normalizedTitle = orphan.title.toLowerCase().replace(/\s+/g, ' ').trim()
                  const match = entries.find((entry) => {
                    const normalizedEntry = entry.toLowerCase().replace(/\s+/g, ' ').trim()
                    return (
                      normalizedEntry === normalizedTitle ||
                      normalizedEntry.startsWith(normalizedTitle) ||
                      normalizedTitle.startsWith(normalizedEntry)
                    )
                  })

                  if (match) {
                    const outputPath = path.join(scanDir, match)
                    logger.info(
                      { title: orphan.title, outputPath },
                      'DownloadManager: Found completed files for orphaned download, triggering import'
                    )
                    orphan.status = 'importing'
                    orphan.progress = 100
                    orphan.outputPath = outputPath
                    if (!orphan.completedAt) {
                      orphan.completedAt = DateTime.now()
                    }
                    await orphan.save()
                    foundOnDisk = true

                    // Trigger import in background
                    this.triggerImport(orphan).catch((error) => {
                      logger.error(
                        { downloadId: orphan.id, err: error },
                        'DownloadManager: Failed to import orphaned download'
                      )
                    })
                    break
                  }
                } catch (scanError) {
                  logger.debug(
                    { scanDir, err: scanError },
                    'DownloadManager: Could not scan directory for orphaned download'
                  )
                }
              }
            }

            if (foundOnDisk) {
              // Already re-queued for import above.
            } else if (hasMediaAssociation && !scannedAny) {
              // Every candidate directory was unreadable — an unmounted share or a
              // misconfigured localPath, not proof the download is gone. Deleting
              // here would discard a completed download's only record.
              logger.warn(
                { title: orphan.title, externalId: orphan.externalId },
                'DownloadManager: Keeping orphaned download, could not read the completed folder'
              )
            } else {
              logger.info(
                { title: orphan.title, externalId: orphan.externalId },
                'DownloadManager: Removing orphaned download'
              )
              await orphan.delete()
            }
          }
        }

        await this.expireUnconfirmedGrabs(client.id)

        break
      }

      case 'nzbget': {
        const config: NzbgetConfig = {
          host: client.settings.host || 'localhost',
          port: client.settings.port || 6789,
          username: client.settings.username,
          password: client.settings.password,
          useSsl: client.settings.useSsl || false,
        }

        const allDownloads = await Download.query().where('downloadClientId', client.id)
        const downloadsByExternalId = new Map<string, Download>()
        for (const dl of allDownloads) {
          if (dl.externalId) {
            downloadsByExternalId.set(dl.externalId, dl)
          }
        }

        const foundExternalIds = new Set<string>()

        // Check queue
        const queue = await nzbgetService.getQueue(config)
        for (const item of queue) {
          const externalId = String(item.NZBID)
          foundExternalIds.add(externalId)

          const download = downloadsByExternalId.get(externalId)
          if (download) {
            const totalSize = item.FileSizeMB * 1024 * 1024
            const downloadedSize = item.DownloadedSizeMB * 1024 * 1024
            download.progress = totalSize > 0 ? (downloadedSize / totalSize) * 100 : 0
            download.status = nzbgetService.mapStatusToDownloadStatus(item.Status)
            download.remainingBytes = item.RemainingFileSizeMB * 1024 * 1024
            await download.save()
          }
        }

        // Check history
        const history = await nzbgetService.getHistory(config)
        for (const item of history.slice(0, 50)) {
          const externalId = String(item.NZBID)
          foundExternalIds.add(externalId)

          const download = downloadsByExternalId.get(externalId)
          if (download && download.status !== 'completed' && download.status !== 'failed') {
            if (item.Status === 'SUCCESS') {
              download.status = 'importing'
              download.progress = 100
              download.outputPath = item.FinalDir || item.DestDir
              if (!download.completedAt) {
                download.completedAt = DateTime.now()
              }
              await download.save()

              // Emit download completed event
              const nzbMediaType = download.movieId
                ? 'movies'
                : download.tvShowId || download.episodeId
                  ? 'tv'
                  : download.bookId
                    ? 'books'
                    : 'music'
              eventEmitter
                .emitDownloadCompleted({
                  media: {
                    id:
                      download.movieId ||
                      download.episodeId ||
                      download.bookId ||
                      download.albumId ||
                      '',
                    title: download.title,
                    mediaType: nzbMediaType,
                  },
                  release: {
                    title: download.title,
                    indexer: download.nzbInfo?.indexer || 'unknown',
                    size: download.sizeBytes ? Number(download.sizeBytes) : undefined,
                    protocol: 'usenet',
                  },
                  downloadClient: client.name,
                  downloadId: download.externalId || download.id,
                  outputPath: download.outputPath || '',
                })
                .catch((err) =>
                  logger.error({ err }, 'DownloadManager: Failed to emit download completed event')
                )

              // Trigger import
              this.triggerImport(download).catch((error) => {
                logger.error(
                  { downloadId: download.id, err: error },
                  'DownloadManager: Failed to import download'
                )
              })
            } else if (nzbgetService.mapStatusToDownloadStatus(item.Status) === 'failed') {
              download.status = 'failed'
              download.errorMessage = `NZBGet: ${item.Status}`
              await download.save()
            }
          }
        }

        break
      }

      case 'qbittorrent': {
        const config: QBittorrentConfig = {
          host: client.settings.host || 'localhost',
          port: client.settings.port || 8080,
          username: client.settings.username,
          password: client.settings.password,
          useSsl: client.settings.useSsl || false,
          category: client.settings.category,
        }

        const allDownloads = await Download.query().where('downloadClientId', client.id)
        const downloadsByExternalId = new Map<string, Download>()
        for (const dl of allDownloads) {
          if (dl.externalId) {
            downloadsByExternalId.set(dl.externalId, dl)
          }
        }

        const torrents = await qbittorrentService.getTorrents(config)
        const foundExternalIds = new Set<string>()

        for (const torrent of torrents) {
          foundExternalIds.add(torrent.hash)

          const download = downloadsByExternalId.get(torrent.hash)
          if (download) {
            download.progress = torrent.progress * 100
            download.status = qbittorrentService.mapStateToStatus(torrent.state)
            download.remainingBytes = torrent.size - torrent.size * torrent.progress
            download.etaSeconds = torrent.eta >= 0 ? torrent.eta : 0

            // Check if completed (seeding)
            if (download.status === 'completed' && download.outputPath !== torrent.content_path) {
              download.outputPath = torrent.content_path
              if (!download.completedAt) {
                download.completedAt = DateTime.now()
              }

              // Emit download completed event
              const qbtMediaType = download.movieId
                ? 'movies'
                : download.tvShowId || download.episodeId
                  ? 'tv'
                  : download.bookId
                    ? 'books'
                    : 'music'
              eventEmitter
                .emitDownloadCompleted({
                  media: {
                    id:
                      download.movieId ||
                      download.episodeId ||
                      download.bookId ||
                      download.albumId ||
                      '',
                    title: download.title,
                    mediaType: qbtMediaType,
                  },
                  release: {
                    title: download.title,
                    indexer: download.nzbInfo?.indexer || 'unknown',
                    size: download.sizeBytes ? Number(download.sizeBytes) : undefined,
                    protocol: 'torrent',
                  },
                  downloadClient: client.name,
                  downloadId: download.externalId || download.id,
                  outputPath: torrent.content_path,
                })
                .catch((err) =>
                  logger.error({ err }, 'DownloadManager: Failed to emit download completed event')
                )

              // Trigger import
              this.triggerImport(download).catch((error) => {
                logger.error(
                  { downloadId: download.id, err: error },
                  'DownloadManager: Failed to import download'
                )
              })
            }

            await download.save()
          }
        }

        // Remove orphaned downloads
        const orphanedDownloads = await Download.query()
          .where('downloadClientId', client.id)
          .whereNotNull('externalId')
          .whereIn('status', ['queued', 'downloading', 'paused'])

        for (const orphan of orphanedDownloads) {
          if (orphan.externalId && !foundExternalIds.has(orphan.externalId)) {
            logger.info(
              { title: orphan.title },
              'DownloadManager: Removing orphaned qBittorrent download'
            )
            await orphan.delete()
          }
        }

        break
      }

      case 'transmission': {
        const config: TransmissionConfig = {
          host: client.settings.host || 'localhost',
          port: client.settings.port || 9091,
          username: client.settings.username,
          password: client.settings.password,
          useSsl: client.settings.useSsl || false,
          urlBase: client.settings.urlBase,
        }

        const allDownloads = await Download.query().where('downloadClientId', client.id)
        const downloadsByExternalId = new Map<string, Download>()
        for (const dl of allDownloads) {
          if (dl.externalId) {
            downloadsByExternalId.set(dl.externalId, dl)
          }
        }

        const torrents = await transmissionService.getTorrents(config)
        const foundExternalIds = new Set<string>()

        for (const torrent of torrents) {
          foundExternalIds.add(torrent.hashString)

          const download = downloadsByExternalId.get(torrent.hashString)
          if (download) {
            download.progress = torrent.percentDone * 100
            download.status = transmissionService.mapStatusToDownloadStatus(
              torrent.status,
              torrent.isFinished
            )
            download.remainingBytes = torrent.totalSize - torrent.downloadedEver
            download.etaSeconds = torrent.eta >= 0 ? torrent.eta : 0

            // Check if completed (seeding)
            if (torrent.isFinished || torrent.percentDone === 1) {
              if (download.status !== 'completed' && download.status !== 'failed') {
                download.status = 'importing'
                download.progress = 100
                download.outputPath = torrent.downloadDir
                if (!download.completedAt) {
                  download.completedAt = DateTime.now()
                }

                // Emit download completed event
                const trMediaType = download.movieId
                  ? 'movies'
                  : download.tvShowId || download.episodeId
                    ? 'tv'
                    : download.bookId
                      ? 'books'
                      : 'music'
                eventEmitter
                  .emitDownloadCompleted({
                    media: {
                      id:
                        download.movieId ||
                        download.episodeId ||
                        download.bookId ||
                        download.albumId ||
                        '',
                      title: download.title,
                      mediaType: trMediaType,
                    },
                    release: {
                      title: download.title,
                      indexer: download.nzbInfo?.indexer || 'unknown',
                      size: download.sizeBytes ? Number(download.sizeBytes) : undefined,
                      protocol: 'torrent',
                    },
                    downloadClient: client.name,
                    downloadId: download.externalId || download.id,
                    outputPath: torrent.downloadDir,
                  })
                  .catch((err) =>
                    logger.error(
                      { err },
                      'DownloadManager: Failed to emit download completed event'
                    )
                  )

                // Trigger import
                this.triggerImport(download).catch((error) => {
                  logger.error(
                    { downloadId: download.id, err: error },
                    'DownloadManager: Failed to import download'
                  )
                })
              }
            }

            if (torrent.error > 0) {
              download.status = 'failed'
              download.errorMessage = torrent.errorString || 'Transmission error'
            }

            await download.save()
          }
        }

        // Remove orphaned downloads
        const orphanedDownloads = await Download.query()
          .where('downloadClientId', client.id)
          .whereNotNull('externalId')
          .whereIn('status', ['queued', 'downloading', 'paused'])

        for (const orphan of orphanedDownloads) {
          if (orphan.externalId && !foundExternalIds.has(orphan.externalId)) {
            logger.info(
              { title: orphan.title },
              'DownloadManager: Removing orphaned Transmission download'
            )
            await orphan.delete()
          }
        }

        break
      }

      case 'deluge': {
        const config: DelugeConfig = {
          host: client.settings.host || 'localhost',
          port: client.settings.port || 8112,
          password: client.settings.password || '',
          useSsl: client.settings.useSsl || false,
        }

        const allDownloads = await Download.query().where('downloadClientId', client.id)
        const downloadsByExternalId = new Map<string, Download>()
        for (const dl of allDownloads) {
          if (dl.externalId) {
            downloadsByExternalId.set(dl.externalId, dl)
          }
        }

        const torrents = await delugeService.getTorrents(config)
        const foundExternalIds = new Set<string>()

        for (const torrent of torrents) {
          foundExternalIds.add(torrent.hash)

          const download = downloadsByExternalId.get(torrent.hash)
          if (download) {
            download.progress = torrent.progress
            download.status = delugeService.mapStateToStatus(torrent.state, torrent.isFinished)
            download.remainingBytes = torrent.totalSize - torrent.totalDone
            download.etaSeconds = torrent.eta >= 0 ? torrent.eta : 0

            if (
              (torrent.isFinished || torrent.state === 'Seeding') &&
              download.status !== 'failed'
            ) {
              if (download.outputPath !== torrent.savePath) {
                download.status = 'importing'
                download.progress = 100
                download.outputPath = torrent.moveCompletedPath || torrent.savePath
                if (!download.completedAt) {
                  download.completedAt = DateTime.now()
                }

                const delMediaType = download.movieId
                  ? 'movies'
                  : download.tvShowId || download.episodeId
                    ? 'tv'
                    : download.bookId
                      ? 'books'
                      : 'music'
                eventEmitter
                  .emitDownloadCompleted({
                    media: {
                      id:
                        download.movieId ||
                        download.episodeId ||
                        download.bookId ||
                        download.albumId ||
                        '',
                      title: download.title,
                      mediaType: delMediaType,
                    },
                    release: {
                      title: download.title,
                      indexer: download.nzbInfo?.indexer || 'unknown',
                      size: download.sizeBytes ? Number(download.sizeBytes) : undefined,
                      protocol: 'torrent',
                    },
                    downloadClient: client.name,
                    downloadId: download.externalId || download.id,
                    outputPath: download.outputPath || '',
                  })
                  .catch((err) =>
                    logger.error(
                      { err },
                      'DownloadManager: Failed to emit download completed event'
                    )
                  )

                this.triggerImport(download).catch((error) => {
                  logger.error(
                    { downloadId: download.id, err: error },
                    'DownloadManager: Failed to import download'
                  )
                })
              }
            }

            await download.save()
          }
        }

        // Remove orphaned downloads
        const orphanedDownloads = await Download.query()
          .where('downloadClientId', client.id)
          .whereNotNull('externalId')
          .whereIn('status', ['queued', 'downloading', 'paused'])

        for (const orphan of orphanedDownloads) {
          if (orphan.externalId && !foundExternalIds.has(orphan.externalId)) {
            logger.info(
              { title: orphan.title },
              'DownloadManager: Removing orphaned Deluge download'
            )
            await orphan.delete()
          }
        }

        break
      }
    }
  }

  /**
   * Public entry-point to (re)trigger an import for a completed download.
   * Used by the stuck-import recovery task and manual retries from the UI.
   */
  async retryImport(download: Download): Promise<void> {
    if (this.importsInFlight.has(download.id)) {
      logger.debug(
        { downloadId: download.id, title: download.title },
        'DownloadManager: retryImport skipped — already in-flight'
      )
      return
    }
    const attempt = (this.importAttempts.get(download.id) || 0) + 1
    if (attempt > DownloadManager.MAX_IMPORT_ATTEMPTS) {
      logger.warn(
        { downloadId: download.id, title: download.title, attempt },
        'DownloadManager: retryImport refused — max attempts exceeded'
      )
      download.status = 'failed'
      download.errorMessage = `Import failed after ${attempt - 1} attempts`
      await download.save()
      return
    }
    this.importAttempts.set(download.id, attempt)
    this.importsInFlight.set(download.id, Date.now())
    try {
      await this.triggerImport(download)
    } finally {
      this.importsInFlight.delete(download.id)
    }
  }

  /**
   * Take the import slot for a download on behalf of another importer (the
   * completed-downloads scanner). False when an import of it is already
   * running here: starting a second one would remux into the same output file.
   * A true result must be paired with releaseImport().
   */
  claimImport(downloadId: string): boolean {
    if (this.importsInFlight.has(downloadId)) return false
    this.importsInFlight.set(downloadId, Date.now())
    return true
  }

  /** Give back a slot taken with claimImport(). */
  releaseImport(downloadId: string): void {
    this.importsInFlight.delete(downloadId)
  }

  /** Test/maintenance hook: reset retry bookkeeping for a download */
  resetImportAttempts(downloadId: string): void {
    this.importAttempts.delete(downloadId)
    this.importsInFlight.delete(downloadId)
  }

  /**
   * Trigger import for a completed download
   * Routes to the appropriate import service based on media type
   */
  private async triggerImport(download: Download): Promise<void> {
    logger.info({ title: download.title }, 'DownloadManager: Starting import')
    logger.debug({ outputPath: download.outputPath }, 'DownloadManager: Original output path')

    try {
      // Apply remote path mapping if configured
      if (download.downloadClientId && download.outputPath) {
        const client = await DownloadClient.find(download.downloadClientId)
        if (client?.settings?.remotePath && client?.settings?.localPath) {
          if (download.outputPath.startsWith(client.settings.remotePath)) {
            const oldPath = download.outputPath
            download.outputPath = download.outputPath.replace(
              client.settings.remotePath,
              client.settings.localPath
            )
            logger.debug(
              { oldPath, newPath: download.outputPath },
              'DownloadManager: Mapped remote path'
            )
            await download.save()
          }
        }
      }

      // If the download has no media linkage (e.g. created from an untracked
      // SABnzbd item), try a one-shot match against the library before bailing.
      const hasMediaLinkage =
        download.albumId ||
        download.movieId ||
        download.tvShowId ||
        download.episodeId ||
        download.bookId
      if (!hasMediaLinkage) {
        const match = await matchTitleToLibrary(download.title)
        if (match) {
          logger.info(
            { title: download.title, matchType: match.type, matchId: match.id },
            'DownloadManager: Recovered media linkage for orphan download'
          )
          if (match.type === 'movie') download.movieId = match.id
          else if (match.type === 'episode') {
            download.tvShowId = match.tvShowId
            download.episodeId = match.id
          } else if (match.type === 'album') download.albumId = match.id
          else if (match.type === 'book') download.bookId = match.id
          await download.save()
        }
      }

      let result: { success: boolean; filesImported: number; errors: string[] }

      // Route to appropriate import service based on media type
      if (download.albumId) {
        // Music album
        logger.info({ albumId: download.albumId }, 'DownloadManager: Importing as music album')
        result = await downloadImportService.importDownload(download, (progress) => {
          logger.debug(
            { phase: progress.phase, current: progress.current, total: progress.total },
            'DownloadManager: Music import progress'
          )
        })
      } else if (download.movieId) {
        // Movie
        logger.info({ movieId: download.movieId }, 'DownloadManager: Importing as movie')
        result = await movieImportService.importDownload(download, (progress) => {
          logger.debug(
            { phase: progress.phase, current: progress.current, total: progress.total },
            'DownloadManager: Movie import progress'
          )
        })
      } else if (download.tvShowId || download.episodeId) {
        // TV Episode
        logger.info(
          { tvShowId: download.tvShowId, episodeId: download.episodeId },
          'DownloadManager: Importing as TV episode'
        )
        result = await episodeImportService.importDownload(download, (progress) => {
          logger.debug(
            { phase: progress.phase, current: progress.current, total: progress.total },
            'DownloadManager: Episode import progress'
          )
        })
      } else if (download.bookId) {
        // Book
        logger.info({ bookId: download.bookId }, 'DownloadManager: Importing as book')
        result = await bookImportService.importDownload(download, (progress) => {
          logger.debug(
            { phase: progress.phase, current: progress.current, total: progress.total },
            'DownloadManager: Book import progress'
          )
        })
      } else {
        // Unknown media type. Nothing about re-grabbing this release would help,
        // so record the failure but do not burn a retry looking for an alternative.
        logger.error({ title: download.title }, 'DownloadManager: Unknown media type')
        await this.failDownload(download, 'Unknown media type - cannot determine import service', {
          searchAlternative: false,
        })
        return
      }

      if (result.success) {
        logger.info(
          { title: download.title, filesImported: result.filesImported },
          'DownloadManager: Import completed'
        )
        download.status = 'completed'
        this.importAttempts.delete(download.id)

        await historyService.recordForDownload(download, 'import_completed', {
          data: { filesImported: result.filesImported, outputPath: download.outputPath },
        })
      } else {
        logger.error(
          { title: download.title, errors: result.errors },
          'DownloadManager: Import failed'
        )
        const importError = result.errors.join('; ') || 'Import failed'
        await this.failDownload(download, importError)

        // Emit import failed event
        const failedMediaType = download.movieId
          ? 'movies'
          : download.tvShowId || download.episodeId
            ? 'tv'
            : download.bookId
              ? 'books'
              : 'music'
        eventEmitter
          .emitImportFailed({
            media: {
              id:
                download.movieId || download.episodeId || download.bookId || download.albumId || '',
              title: download.title,
              mediaType: failedMediaType,
            },
            errorMessage: importError,
            downloadId: download.externalId || download.id,
          })
          .catch((err) =>
            logger.error({ err }, 'DownloadManager: Failed to emit import failed event')
          )
      }

      await download.save()
    } catch (error) {
      logger.error({ title: download.title, err: error }, 'DownloadManager: Import error')
      await this.failDownload(
        download,
        error instanceof Error ? error.message : 'Import failed'
      ).catch((failError) =>
        logger.error({ err: failError }, 'DownloadManager: Failed to record import failure')
      )

      // Emit import failed event for unexpected errors
      const errorMediaType = download.movieId
        ? 'movies'
        : download.tvShowId || download.episodeId
          ? 'tv'
          : download.bookId
            ? 'books'
            : 'music'
      eventEmitter
        .emitImportFailed({
          media: {
            id: download.movieId || download.episodeId || download.bookId || download.albumId || '',
            title: download.title,
            mediaType: errorMediaType,
          },
          errorMessage: error instanceof Error ? error.message : 'Import failed',
          downloadId: download.externalId || download.id,
        })
        .catch((err) =>
          logger.error({ err }, 'DownloadManager: Failed to emit import failed event')
        )
    }
  }

  /**
   * Public entry point to the shared terminal-failure path, for callers outside
   * this class that own their own import loop (the completed-downloads scanner).
   * Using it keeps blacklisting, alternative search and history consistent no
   * matter which code path noticed the failure.
   */
  async markFailed(
    download: Download,
    errorMessage: string,
    options: { searchAlternative?: boolean } = {}
  ): Promise<void> {
    return this.failDownload(download, errorMessage, options)
  }

  /**
   * The single terminal-failure path for a download.
   *
   * Marks the download failed, blacklists the release so the same guid is not
   * re-grabbed on the next cycle, and looks for an alternative. Every terminal
   * failure must go through here — when import failures bypassed it, the same
   * unusable release was re-grabbed hourly forever.
   */
  private async failDownload(
    download: Download,
    errorMessage: string,
    options: { searchAlternative?: boolean } = {}
  ): Promise<void> {
    const { searchAlternative = true } = options

    // Re-entry guard: refreshClientQueue and triggerImport can both land on the
    // same download, and blacklisting twice would reset the 30-day expiry.
    const alreadyFailed = download.status === 'failed'

    download.status = 'failed'
    download.errorMessage = errorMessage
    await download.save()

    if (alreadyFailed) return

    // An import that got far enough to run and then failed is a different event
    // from never getting the bytes at all; the distinction is what makes the log
    // worth reading.
    const isImportFailure = blacklistService.determineFailureType(errorMessage) === 'import_failed'
    await historyService.recordForDownload(
      download,
      isImportFailure ? 'import_failed' : 'download_failed',
      { data: { error: errorMessage } }
    )

    const guid = download.nzbInfo?.guid || download.externalId || ''
    const indexer = download.nzbInfo?.indexer || 'unknown'

    if (!blacklistService.shouldBlacklist(errorMessage)) {
      logger.warn(
        { title: download.title, error: errorMessage },
        'DownloadManager: Download failed for an environmental reason (not blacklisting)'
      )
    } else if (!guid) {
      logger.warn(
        { title: download.title, error: errorMessage },
        'DownloadManager: Cannot blacklist failed release, no guid recorded'
      )
    } else {
      logger.info(
        { title: download.title, guid, indexer },
        'DownloadManager: Blacklisting failed release'
      )
      try {
        await blacklistService.blacklist({
          guid,
          indexer,
          title: download.title,
          movieId: download.movieId,
          episodeId: download.episodeId,
          albumId: download.albumId,
          bookId: download.bookId,
          reason: errorMessage,
          failureType: blacklistService.determineFailureType(errorMessage),
        })
      } catch (error) {
        logger.error(
          { title: download.title, guid, err: error },
          'DownloadManager: Failed to blacklist release'
        )
      }
    }

    if (!searchAlternative) return

    // Retry accounting is deliberately outside the blacklist gate: an
    // environmental failure should still let us try again, and a release we
    // could not blacklist for lack of a guid should not stop the search either.
    const hasExceeded = await blacklistService.hasExceededRetries({
      movieId: download.movieId,
      episodeId: download.episodeId,
      albumId: download.albumId,
      bookId: download.bookId,
    })

    if (hasExceeded) {
      logger.info(
        { title: download.title },
        'DownloadManager: Max retries exceeded, not searching for alternatives'
      )
      return
    }

    logger.info({ title: download.title }, 'DownloadManager: Searching for alternative release')
    this.triggerAlternativeSearch(download).catch((error) => {
      logger.error(
        { title: download.title, err: error },
        'DownloadManager: Failed to find alternative'
      )
    })
  }

  /**
   * Search for and grab an alternative release after a failure
   * Imports requestedSearchTask dynamically to avoid circular dependency
   */
  private async triggerAlternativeSearch(failedDownload: Download): Promise<void> {
    // Dynamic import to avoid circular dependency
    const { requestedSearchTask } = await import('#services/tasks/requested_search_task')

    try {
      if (failedDownload.movieId) {
        const result = await requestedSearchTask.searchSingleMovie(failedDownload.movieId)
        if (result.grabbed) {
          logger.info(
            { title: failedDownload.title },
            'DownloadManager: Found and grabbed alternative movie'
          )
        } else if (result.error) {
          logger.info(
            { title: failedDownload.title, error: result.error },
            'DownloadManager: No alternative found for movie'
          )
        } else {
          logger.info(
            { title: failedDownload.title },
            'DownloadManager: No alternative releases available for movie'
          )
        }
      } else if (failedDownload.episodeId) {
        const result = await requestedSearchTask.searchSingleEpisode(failedDownload.episodeId)
        if (result.grabbed) {
          logger.info(
            { title: failedDownload.title },
            'DownloadManager: Found and grabbed alternative episode'
          )
        } else if (result.error) {
          logger.info(
            { title: failedDownload.title, error: result.error },
            'DownloadManager: No alternative found for episode'
          )
        } else {
          logger.info(
            { title: failedDownload.title },
            'DownloadManager: No alternative releases available for episode'
          )
        }
      } else if (failedDownload.albumId && !failedDownload.nzbInfo?.trackId) {
        const result = await requestedSearchTask.searchSingleAlbum(failedDownload.albumId)
        if (result.grabbed) {
          logger.info(
            { title: failedDownload.title },
            'DownloadManager: Found and grabbed alternative album'
          )
        } else if (result.error) {
          logger.info(
            { title: failedDownload.title, error: result.error },
            'DownloadManager: No alternative found for album'
          )
        } else {
          logger.info(
            { title: failedDownload.title },
            'DownloadManager: No alternative releases available for album'
          )
        }
      } else if (failedDownload.bookId) {
        const result = await requestedSearchTask.searchSingleBook(failedDownload.bookId)
        if (result.grabbed) {
          logger.info(
            { title: failedDownload.title },
            'DownloadManager: Found and grabbed alternative book'
          )
        } else if (result.error) {
          logger.info(
            { title: failedDownload.title, error: result.error },
            'DownloadManager: No alternative found for book'
          )
        } else {
          logger.info(
            { title: failedDownload.title },
            'DownloadManager: No alternative releases available for book'
          )
        }
      }
    } catch (error) {
      logger.error({ err: error }, 'DownloadManager: Error searching for alternative')
    }
  }

  /**
   * Map SABnzbd status to our status
   */
  private mapSabnzbdStatus(
    status: string
  ): 'queued' | 'downloading' | 'paused' | 'completed' | 'failed' | 'importing' {
    switch (status) {
      case 'Downloading':
      case 'Grabbing':
      case 'Fetching':
        return 'downloading'
      case 'Paused':
        return 'paused'
      case 'Queued':
        return 'queued'
      // Post-processing states - show as importing
      case 'Verifying':
      case 'Repairing':
      case 'Extracting':
      case 'Moving':
      case 'Running':
        return 'importing'
      default:
        return 'queued'
    }
  }

  /**
   * Parse SABnzbd time left string to seconds
   */
  private parseTimeLeft(timeleft: string): number {
    if (!timeleft || timeleft === 'Unknown') return 0

    const parts = timeleft.split(':')
    if (parts.length === 3) {
      return (
        Number.parseInt(parts[0]) * 3600 +
        Number.parseInt(parts[1]) * 60 +
        Number.parseInt(parts[2])
      )
    }
    return 0
  }

  /**
   * Cancel every in-flight download for a movie and delete what it fetched.
   * Called before the movie is removed: once the row is gone the download's
   * movie_id is nulled, so the finished job can't be imported ("Unknown media
   * type") and its folder is left for the folder scanner to adopt.
   */
  async cancelActiveForMovie(movieId: string): Promise<number> {
    const active = await Download.query()
      .where('movieId', movieId)
      .whereIn('status', ['queued', 'downloading', 'paused'])
    for (const download of active) {
      try {
        await this.cancel(download.id, true)
      } catch (error) {
        logger.warn(
          { downloadId: download.id, movieId, err: error },
          'DownloadManager: Failed to cancel download for removed movie'
        )
      }
    }
    return active.length
  }

  /**
   * Cancel a download
   */
  async cancel(downloadId: string, deleteFiles = false): Promise<void> {
    const download = await Download.query()
      .where('id', downloadId)
      .preload('downloadClient')
      .first()

    if (!download) {
      throw new Error('Download not found')
    }

    if (download.externalId && download.downloadClient) {
      const client = download.downloadClient

      // For imports that already completed in the download client, deletion may fail
      // (item no longer in queue). That's fine — we still remove the DB record below.
      try {
        switch (client.type) {
          case 'sabnzbd': {
            const config: SabnzbdConfig = {
              host: client.settings.host || 'localhost',
              port: client.settings.port || 8080,
              apiKey: client.settings.apiKey || '',
              useSsl: client.settings.useSsl || false,
            }

            await sabnzbdService.delete(config, download.externalId, deleteFiles)
            break
          }

          case 'nzbget': {
            const config: NzbgetConfig = {
              host: client.settings.host || 'localhost',
              port: client.settings.port || 6789,
              username: client.settings.username,
              password: client.settings.password,
              useSsl: client.settings.useSsl || false,
            }

            const nzbId = Number.parseInt(download.externalId, 10)
            // Try to delete from queue first, then from history
            try {
              await nzbgetService.deleteFromQueue(config, nzbId)
            } catch {
              await nzbgetService.deleteFromHistory(config, nzbId, deleteFiles)
            }
            break
          }

          case 'qbittorrent': {
            const config: QBittorrentConfig = {
              host: client.settings.host || 'localhost',
              port: client.settings.port || 8080,
              username: client.settings.username,
              password: client.settings.password,
              useSsl: client.settings.useSsl || false,
            }

            await qbittorrentService.delete(config, download.externalId, deleteFiles)
            break
          }

          case 'transmission': {
            const config: TransmissionConfig = {
              host: client.settings.host || 'localhost',
              port: client.settings.port || 9091,
              username: client.settings.username,
              password: client.settings.password,
              useSsl: client.settings.useSsl || false,
              urlBase: client.settings.urlBase,
            }

            // Find the torrent by hash to get its numeric ID
            const torrents = await transmissionService.getTorrents(config)
            const torrent = torrents.find((t) => t.hashString === download.externalId)
            if (torrent) {
              await transmissionService.remove(config, torrent.id, deleteFiles)
            }
            break
          }

          case 'deluge': {
            const config: DelugeConfig = {
              host: client.settings.host || 'localhost',
              port: client.settings.port || 8112,
              password: client.settings.password || '',
              useSsl: client.settings.useSsl || false,
            }

            await delugeService.remove(config, download.externalId, deleteFiles)
            break
          }
        }
      } catch (error) {
        logger.warn(
          { downloadId, err: error },
          'DownloadManager: Failed to remove from download client (may already be completed)'
        )
      }
    }

    // For completed/importing downloads, also delete the output files from disk
    if (deleteFiles && download.outputPath) {
      let localPath = download.outputPath
      if (
        download.downloadClient?.settings?.remotePath &&
        download.downloadClient?.settings?.localPath
      ) {
        if (localPath.startsWith(download.downloadClient.settings.remotePath)) {
          localPath = localPath.replace(
            download.downloadClient.settings.remotePath,
            download.downloadClient.settings.localPath
          )
        }
      }

      try {
        await fs.rm(localPath, { recursive: true, force: true })
        logger.info({ path: localPath }, 'DownloadManager: Deleted output files')
      } catch (error) {
        logger.warn(
          { path: localPath, err: error },
          'DownloadManager: Failed to delete output files'
        )
      }
    }

    await download.delete()
  }

  /**
   * Test a download client connection
   */
  async testClient(
    type: string,
    settings: {
      host?: string
      port?: number
      apiKey?: string
      username?: string
      password?: string
      useSsl?: boolean
      urlBase?: string
    }
  ): Promise<{
    success: boolean
    version?: string
    error?: string
    remotePath?: string
    pathAccessible?: boolean
    remoteTempPath?: string
  }> {
    switch (type) {
      case 'sabnzbd': {
        const config: SabnzbdConfig = {
          host: settings.host || 'localhost',
          port: settings.port || 8080,
          apiKey: settings.apiKey || '',
          useSsl: settings.useSsl || false,
        }

        const result = await sabnzbdService.testConnection(config)

        if (result.success) {
          // Also fetch the complete directory to help with path mapping
          try {
            const sabConfig = await sabnzbdService.getConfig(config)
            if (sabConfig.completeDir) {
              // Check if the path is accessible locally
              let pathAccessible = false
              try {
                await fs.access(sabConfig.completeDir)
                pathAccessible = true
              } catch {
                pathAccessible = false
              }

              return {
                ...result,
                remotePath: sabConfig.completeDir,
                pathAccessible,
                remoteTempPath: sabConfig.incompleteDir,
              }
            }
          } catch {
            // Ignore config fetch errors, connection still succeeded
          }
        }

        return result
      }

      case 'nzbget': {
        const config: NzbgetConfig = {
          host: settings.host || 'localhost',
          port: settings.port || 6789,
          username: settings.username,
          password: settings.password,
          useSsl: settings.useSsl || false,
        }

        const result = await nzbgetService.testConnection(config)

        if (result.success) {
          // Get the destination directory for path mapping
          try {
            const destDir = await nzbgetService.getConfigValue(config, 'DestDir')
            if (destDir) {
              let pathAccessible = false
              try {
                await fs.access(destDir)
                pathAccessible = true
              } catch {
                pathAccessible = false
              }

              return {
                ...result,
                remotePath: destDir,
                pathAccessible,
              }
            }
          } catch {
            // Ignore config fetch errors
          }
        }

        return result
      }

      case 'qbittorrent': {
        const config: QBittorrentConfig = {
          host: settings.host || 'localhost',
          port: settings.port || 8080,
          username: settings.username,
          password: settings.password,
          useSsl: settings.useSsl || false,
        }

        return qbittorrentService.testConnection(config)
      }

      case 'transmission': {
        const config: TransmissionConfig = {
          host: settings.host || 'localhost',
          port: settings.port || 9091,
          username: settings.username,
          password: settings.password,
          useSsl: settings.useSsl || false,
          urlBase: settings.urlBase,
        }

        return transmissionService.testConnection(config)
      }

      case 'deluge': {
        const config: DelugeConfig = {
          host: settings.host || 'localhost',
          port: settings.port || 8112,
          password: settings.password || '',
          useSsl: settings.useSsl || false,
        }

        return delugeService.testConnection(config)
      }

      default:
        return { success: false, error: `Unsupported client type: ${type}` }
    }
  }
}

export const downloadManager = new DownloadManager()
