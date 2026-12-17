import type { HttpContext } from '@adonisjs/core/http'
import db from '@adonisjs/lucid/services/db'
import { DateTime } from 'luxon'
import Download from '#models/download'
import { failureSeveritySql, type FailureSeverity } from '#utils/failure_severity'
import DownloadClient from '#models/download_client'
import { downloadManager } from '#services/download_clients/download_manager'
import { downloadImportService } from '#services/media/download_import_service'
import { bookImportService } from '#services/media/book_import_service'
import { movieImportService } from '#services/media/movie_import_service'
import { episodeImportService } from '#services/media/episode_import_service'
import { sabnzbdService, type SabnzbdConfig } from '#services/download_clients/sabnzbd_service'
import Movie from '#models/movie'
import Episode from '#models/episode'
import Book from '#models/book'
import { isUpgrade } from '#services/quality/quality_scorer'
import type { MediaType } from '#services/quality/quality_parser'
import type { QualityItem } from '#models/quality_profile'
import {
  isStuckImporting,
  stuckImportingThreshold,
} from '#services/tasks/stuck_import_recovery_task'

const HISTORY_STATUSES = ['completed', 'failed', 'importing'] as const
type HistoryStatus = (typeof HISTORY_STATUSES)[number]

export default class QueueController {
  private static lastRefresh: Date | null = null
  private static isRefreshing = false
  private static REFRESH_INTERVAL_MS = 5000 // Refresh from SABnzbd at most every 5 seconds

  /**
   * Get active download queue - triggers background refresh if stale, returns cached data immediately
   */
  async index({ response }: HttpContext) {
    // Trigger a background refresh from SABnzbd if it's been more than 5 seconds
    // This is non-blocking to prevent UI freezes when SABnzbd is slow/unresponsive
    const now = new Date()
    if (
      !QueueController.isRefreshing &&
      (!QueueController.lastRefresh ||
        now.getTime() - QueueController.lastRefresh.getTime() > QueueController.REFRESH_INTERVAL_MS)
    ) {
      QueueController.isRefreshing = true
      QueueController.lastRefresh = now

      // Fire and forget - don't await
      downloadManager
        .refreshQueue()
        .catch((error) => {
          console.error('[QueueController] Background refresh failed:', error)
        })
        .finally(() => {
          QueueController.isRefreshing = false
        })
    }

    // Always return cached queue data immediately (from database)
    const queue = await downloadManager.getQueue()
    return response.json(queue)
  }

  /**
   * Refresh queue status from download clients
   */
  async refresh({ response }: HttpContext) {
    await downloadManager.refreshQueue()
    const queue = await downloadManager.getQueue()
    return response.json(queue)
  }

  /**
   * Cancel a download
   */
  async destroy({ params, request, response }: HttpContext) {
    const deleteFilesInput = request.input('deleteFiles', false)
    const deleteFiles = deleteFilesInput === true || deleteFilesInput === 'true'

    try {
      await downloadManager.cancel(params.id, deleteFiles)
      return response.noContent()
    } catch (error) {
      return response.badRequest({
        error: error instanceof Error ? error.message : 'Failed to cancel download',
      })
    }
  }

  /**
   * Get download history
   */
  async history({ request, response }: HttpContext) {
    const page = request.input('page', 1)
    const limit = request.input('limit', 50)
    const status = request.input('status')

    // Allow filtering to one status: the Activity queue pulls failed and
    // importing rows separately for its "Needs attention" band.
    const statuses: HistoryStatus[] = (HISTORY_STATUSES as readonly string[]).includes(status)
      ? [status as HistoryStatus]
      : ['completed', 'failed']

    // 'attention' keeps the failures a person has to act on; 'routine' the ones
    // Hamster handles by itself (see failure_severity.ts).
    const severity = request.input('severity')
    const severitySql = failureSeveritySql()

    const query = Download.query()
      .whereIn('status', statuses)
      .select('downloads.*')
      .select(db.raw(`${severitySql.sql} as failure_severity`, severitySql.bindings))
    if (severity === 'attention') {
      query.whereRaw(`${severitySql.sql} = 'error'`, severitySql.bindings)
    } else if (severity === 'routine') {
      query.whereRaw(`${severitySql.sql} <> 'error'`, severitySql.bindings)
    }

    const downloads = await query
      .preload('album')
      .preload('book')
      .preload('downloadClient')
      // Failed rows often have no completedAt — fall back to updatedAt so
      // they don't all sink to the bottom of the result set.
      .orderByRaw('COALESCE(completed_at, updated_at, started_at) DESC')
      .paginate(page, limit)

    const now = DateTime.now()
    return response.json({
      data: downloads.all().map((d) => ({
        id: d.id,
        title: d.title,
        status: d.status,
        size: d.sizeBytes,
        mediaType: d.mediaType,
        albumId: d.albumId,
        albumTitle: d.album?.title,
        coverUrl: d.album?.imageUrl ?? d.book?.coverUrl ?? null,
        movieId: d.movieId,
        tvShowId: d.tvShowId,
        episodeId: d.episodeId,
        bookId: d.bookId,
        downloadClient: d.downloadClient?.name,
        errorMessage: d.errorMessage,
        severity: d.status === 'failed' ? (d.$extras.failure_severity as FailureSeverity) : null,
        startedAt: d.startedAt?.toISO(),
        completedAt: d.completedAt?.toISO(),
        updatedAt: d.updatedAt?.toISO() ?? null,
        stuck: isStuckImporting(d, now),
      })),
      meta: {
        total: downloads.total,
        perPage: downloads.perPage,
        currentPage: downloads.currentPage,
        lastPage: downloads.lastPage,
      },
    })
  }

  /**
   * Cheap counts for the Activity badges: database COUNTs only, never a
   * download-client call or a completed-folder scan, so it is safe to poll.
   *
   *   active           — queued, downloading or paused in a client
   *   failed           — failures a person has to act on
   *   failedRoutine    — failures Hamster handles by itself (bad release,
   *                      network hiccup, item already in the library)
   *   importing        — every download currently being imported
   *   stuckImporting   — the subset of those untouched past the recovery threshold
   *   unmatchedPending — scanned files nobody has matched or ignored yet
   */
  async counts({ response }: HttpContext) {
    const threshold = stuckImportingThreshold().toSQL()!
    const severity = failureSeveritySql()

    const [downloads, unmatched] = await Promise.all([
      db
        .from('downloads')
        .select(
          db.raw(
            "count(*) filter (where status in ('queued', 'downloading', 'paused'))::int as active"
          ),
          db.raw(
            `count(*) filter (where status = 'failed' and ${severity.sql} = 'error')::int as failed`,
            severity.bindings
          ),
          db.raw(
            `count(*) filter (where status = 'failed' and ${severity.sql} <> 'error')::int as failed_routine`,
            severity.bindings
          ),
          db.raw("count(*) filter (where status = 'importing')::int as importing"),
          db.raw(
            `count(*) filter (
              where status = 'importing'
                and (completed_at < ? or completed_at is null)
                and (updated_at < ? or updated_at is null)
            )::int as stuck_importing`,
            [threshold, threshold]
          )
        )
        .first(),
      db.from('unmatched_files').where('status', 'pending').count('* as total').first(),
    ])

    return response.json({
      active: Number(downloads?.active ?? 0),
      failed: Number(downloads?.failed ?? 0),
      failedRoutine: Number(downloads?.failed_routine ?? 0),
      importing: Number(downloads?.importing ?? 0),
      stuckImporting: Number(downloads?.stuck_importing ?? 0),
      unmatchedPending: Number(unmatched?.total ?? 0),
    })
  }

  /**
   * Grab a release
   */
  async grab({ request, response }: HttpContext) {
    const {
      title,
      downloadUrl,
      size,
      albumId,
      movieId,
      tvShowId,
      episodeId,
      bookId,
      releaseId,
      indexerId,
      indexerName,
      guid,
      downloadClientId,
      replaceExisting,
    } = request.only([
      'title',
      'downloadUrl',
      'size',
      'albumId',
      'movieId',
      'tvShowId',
      'episodeId',
      'bookId',
      'releaseId',
      'indexerId',
      'indexerName',
      'guid',
      'downloadClientId',
      'replaceExisting',
    ])

    if (!title || !downloadUrl) {
      return response.badRequest({ error: 'Title and download URL are required' })
    }

    try {
      const download = await downloadManager.grab({
        title,
        downloadUrl,
        size,
        albumId,
        movieId,
        tvShowId,
        episodeId,
        bookId,
        releaseId,
        indexerId,
        indexerName,
        guid,
        downloadClientId: downloadClientId ? Number(downloadClientId) : undefined,
        replaceExisting: replaceExisting === true || replaceExisting === 'true',
      })

      return response.created({
        id: download.id,
        title: download.title,
        status: download.status,
      })
    } catch (error) {
      return response.badRequest({
        error: error instanceof Error ? error.message : 'Failed to grab release',
      })
    }
  }

  /**
   * Scan and import completed downloads
   */
  async scanCompleted({ response }: HttpContext) {
    try {
      const results = {
        scanned: 0,
        updated: 0,
        imported: 0,
        failed: 0,
        errors: [] as string[],
      }

      // First, check SABnzbd history to update any stuck downloads
      const clients = await DownloadClient.query().where('enabled', true)

      for (const client of clients) {
        if (client.type === 'sabnzbd') {
          const config: SabnzbdConfig = {
            host: client.settings.host || 'localhost',
            port: client.settings.port || 8080,
            apiKey: client.settings.apiKey || '',
            useSsl: client.settings.useSsl || false,
          }

          try {
            const history = await sabnzbdService.getHistory(config, 50)

            for (const slot of history.slots) {
              // Find download by externalId
              const download = await Download.query()
                .where('downloadClientId', client.id)
                .where('externalId', slot.nzo_id)
                .whereIn('status', ['queued', 'downloading', 'paused'])
                .first()

              if (download && slot.status === 'Completed') {
                download.status = 'importing'
                download.progress = 100
                download.outputPath = slot.storage
                await download.save()
                results.updated++
              }
            }
          } catch (error) {
            console.error(`Failed to check SABnzbd history for ${client.name}:`, error)
          }
        }
      }

      // Now find all downloads that can be imported (any media type)
      const completedDownloads = await Download.query()
        .whereNotNull('outputPath')
        .whereIn('status', ['completed', 'importing'])
        .where((query) => {
          query
            .whereNotNull('albumId')
            .orWhereNotNull('bookId')
            .orWhereNotNull('movieId')
            .orWhereNotNull('episodeId')
        })
        .preload('album')

      // Also check for downloads without any media association that might need manual matching
      const orphanedDownloads = await Download.query()
        .whereNotNull('outputPath')
        .whereIn('status', ['completed', 'importing'])
        .whereNull('albumId')
        .whereNull('bookId')
        .whereNull('movieId')
        .whereNull('episodeId')

      if (orphanedDownloads.length > 0) {
        results.errors.push(
          `Found ${orphanedDownloads.length} completed downloads without media association: ${orphanedDownloads.map((d) => d.title).join(', ')}`
        )
      }

      for (const download of completedDownloads) {
        results.scanned++

        console.log(`Attempting to import: ${download.title}`)
        console.log(`  Output path: ${download.outputPath}`)
        console.log(
          `  Album ID: ${download.albumId}, Book ID: ${download.bookId}, Movie ID: ${download.movieId}, Episode ID: ${download.episodeId}`
        )

        try {
          let importResult: { success: boolean; filesImported: number; errors: string[] }

          // Use appropriate import service based on media type
          if (download.albumId) {
            importResult = await downloadImportService.importDownload(download)
          } else if (download.bookId) {
            importResult = await bookImportService.importDownload(download)
          } else if (download.movieId) {
            importResult = await movieImportService.importDownload(download)
          } else if (download.episodeId) {
            importResult = await episodeImportService.importDownload(download)
          } else {
            continue // Should not happen due to query filter
          }

          console.log(
            `  Import result: ${importResult.filesImported} files, errors: ${importResult.errors.join(', ')}`
          )

          if (importResult.success && importResult.filesImported > 0) {
            results.imported++
            download.status = 'completed'
            await download.save()
          } else if (importResult.errors.length > 0) {
            results.failed++
            results.errors.push(`${download.title}: ${importResult.errors.join(', ')}`)
          }
        } catch (error) {
          results.failed++
          const errorMsg = error instanceof Error ? error.message : 'Unknown error'
          console.error(`  Import error: ${errorMsg}`)
          results.errors.push(`${download.title}: ${errorMsg}`)
        }
      }

      return response.json({
        message: `Updated ${results.updated}, scanned ${results.scanned} downloads, imported ${results.imported}, failed ${results.failed}`,
        ...results,
      })
    } catch (error) {
      return response.badRequest({
        error: error instanceof Error ? error.message : 'Failed to scan completed downloads',
      })
    }
  }

  /**
   * Debug endpoint to see raw data
   */
  async debug({ response }: HttpContext) {
    const downloads = await Download.query()
      .preload('downloadClient')
      .orderBy('createdAt', 'desc')
      .limit(20)

    const clients = await DownloadClient.query().where('enabled', true)
    const historyData: Record<string, unknown[]> = {}

    for (const client of clients) {
      if (client.type === 'sabnzbd') {
        const config: SabnzbdConfig = {
          host: client.settings.host || 'localhost',
          port: client.settings.port || 8080,
          apiKey: client.settings.apiKey || '',
          useSsl: client.settings.useSsl || false,
        }

        try {
          const history = await sabnzbdService.getHistory(config, 20)
          historyData[client.name] = history.slots.map((s) => ({
            nzo_id: s.nzo_id,
            name: s.name,
            status: s.status,
            storage: s.storage,
          }))
        } catch (error) {
          historyData[client.name] = [{ error: String(error) }]
        }
      }
    }

    return response.json({
      downloads: downloads.map((d) => ({
        id: d.id,
        title: d.title,
        status: d.status,
        externalId: d.externalId,
        outputPath: d.outputPath,
        albumId: d.albumId,
        clientName: d.downloadClient?.name,
      })),
      sabnzbdHistory: historyData,
    })
  }

  /**
   * Manually import a specific download
   */
  async import({ params, response }: HttpContext) {
    try {
      const download = await Download.query()
        .where('id', params.id)
        .whereNotNull('outputPath')
        .first()

      if (!download) {
        return response.notFound({ error: 'Download not found or has no output path' })
      }

      let result: { success: boolean; filesImported: number; errors: string[] }

      // Use appropriate import service based on media type
      if (download.albumId) {
        result = await downloadImportService.importDownload(download)
      } else if (download.bookId) {
        result = await bookImportService.importDownload(download)
      } else if (download.movieId) {
        result = await movieImportService.importDownload(download)
      } else if (download.episodeId) {
        result = await episodeImportService.importDownload(download)
      } else {
        return response.badRequest({ error: 'Download has no associated media' })
      }

      if (result.success) {
        download.status = 'completed'
        await download.save()
        return response.json({
          message: `Imported ${result.filesImported} files`,
          ...result,
        })
      } else {
        return response.badRequest({
          error: result.errors.join('; ') || 'Import failed',
          ...result,
        })
      }
    } catch (error) {
      return response.badRequest({
        error: error instanceof Error ? error.message : 'Failed to import download',
      })
    }
  }

  /**
   * Retry a failed download import
   */
  async retryImport({ params, response }: HttpContext) {
    try {
      const download = await Download.query()
        .where('id', params.id)
        .whereNotNull('outputPath')
        .first()

      if (!download) {
        return response.notFound({ error: 'Download not found or has no output path' })
      }

      if (download.status !== 'failed' && download.status !== 'importing') {
        return response.badRequest({ error: 'Only failed or stuck imports can be retried' })
      }

      // Reset status to importing
      download.status = 'importing'
      download.errorMessage = null
      await download.save()

      let result: { success: boolean; filesImported: number; errors: string[] }

      // Use appropriate import service based on media type
      if (download.albumId) {
        result = await downloadImportService.importDownload(download)
      } else if (download.bookId) {
        result = await bookImportService.importDownload(download)
      } else if (download.movieId) {
        result = await movieImportService.importDownload(download)
      } else if (download.episodeId) {
        result = await episodeImportService.importDownload(download)
      } else {
        return response.badRequest({ error: 'Download has no associated media' })
      }

      if (result.success) {
        download.status = 'completed'
        await download.save()
        return response.json({
          message: `Imported ${result.filesImported} files`,
          ...result,
        })
      } else {
        download.status = 'failed'
        download.errorMessage = result.errors.join('; ') || 'Import failed'
        await download.save()
        return response.badRequest({
          error: result.errors.join('; ') || 'Import failed',
          ...result,
        })
      }
    } catch (error) {
      return response.badRequest({
        error: error instanceof Error ? error.message : 'Failed to retry import',
      })
    }
  }

  /**
   * Get all failed downloads with their error messages
   */
  async failed({ response }: HttpContext) {
    const downloads = await Download.query()
      .where('status', 'failed')
      .orderBy('createdAt', 'desc')
      .limit(50)

    return response.json(
      downloads.map((d) => ({
        id: d.id,
        title: d.title,
        status: d.status,
        errorMessage: d.errorMessage,
        outputPath: d.outputPath,
        albumId: d.albumId,
        bookId: d.bookId,
        movieId: d.movieId,
        episodeId: d.episodeId,
        createdAt: d.createdAt?.toISO(),
      }))
    )
  }

  /**
   * Clear all failed downloads (removes from database, doesn't touch files)
   */
  async clearFailed({ request, response }: HttpContext) {
    // ?severity=attention|routine clears one band of the Activity queue only.
    const severity = request.input('severity')
    const severitySql = failureSeveritySql()
    const query = Download.query().where('status', 'failed')
    if (severity === 'attention') {
      query.whereRaw(`${severitySql.sql} = 'error'`, severitySql.bindings)
    } else if (severity === 'routine') {
      query.whereRaw(`${severitySql.sql} <> 'error'`, severitySql.bindings)
    }
    const deleted = await query.delete()

    return response.json({
      message: `Cleared ${deleted} failed downloads`,
      count: deleted,
    })
  }

  /**
   * Search for all requested items and grab releases
   */
  async searchRequested({ response }: HttpContext) {
    const { requestedSearchTask } = await import('#services/tasks/requested_search_task')

    if (requestedSearchTask.running) {
      return response.json({
        status: 'running',
        message: 'Search is already in progress',
      })
    }

    // Run the search in background
    requestedSearchTask.run().catch(console.error)

    return response.json({
      status: 'started',
      message: 'Search for requested items started',
    })
  }

  /**
   * Extract a normalized media identity key from a release filename.
   * Pulls out title + year (e.g. "scott pilgrim vs the world 2010") so that
   * different releases for the same movie/show group together.
   */
  private extractMediaKey(filename: string): string {
    // Normalize separators: dots, underscores, hyphens → spaces
    let name = filename.replace(/[._]/g, ' ')

    // Try to match "Title Year" before quality/format keywords
    const match = name.match(/^(.+?\b(?:19|20)\d{2})\b.*$/i)
    if (match) {
      return match[1].toLowerCase().replace(/\s+/g, ' ').trim()
    }

    // Try matching up to common quality/format keywords for titles without a year
    const keywordMatch = name.match(
      /^(.+?)\s*\b(?:720p|1080p|2160p|4k|bluray|blu-ray|web-?dl|webrip|hdtv|dvd|remux|complete|uhd|hdr|sdr|x264|x265|h264|h265|hevc|avc|flac|mp3|dts|truehd|atmos)\b/i
    )
    if (keywordMatch) {
      return keywordMatch[1].toLowerCase().replace(/\s+/g, ' ').trim()
    }

    // Fallback: use full normalized name
    return name.toLowerCase().replace(/\s+/g, ' ').trim()
  }

  /**
   * Deduplicate queue by removing duplicate downloads directly from download clients.
   * Groups by media identity (title+year) in the download client queue and keeps the
   * most progressed entry. Also removes downloads for already-downloaded media.
   */
  async deduplicateQueue({ response }: HttpContext) {
    try {
      let removed = 0
      const clients = await DownloadClient.query().where('enabled', true)

      for (const client of clients) {
        if (client.type !== 'sabnzbd') continue

        const config: SabnzbdConfig = {
          host: client.settings.host || 'localhost',
          port: client.settings.port || 8080,
          apiKey: client.settings.apiKey || '',
          useSsl: client.settings.useSsl || false,
        }

        // Fetch all items from SABnzbd
        const queue = await sabnzbdService.getQueue(config, 10000)

        // Build lookup: nzo_id → DB Download record (if tracked)
        const allDbDownloads = await Download.query().where('downloadClientId', client.id)
        const dbByExternalId = new Map<string, Download>()
        for (const dl of allDbDownloads) {
          if (dl.externalId) dbByExternalId.set(dl.externalId, dl)
        }

        // Track which nzo_ids we've already deleted (to avoid double-deleting)
        const deleted = new Set<string>()

        // --- Pass 1: Group SABnzbd items by media identity and deduplicate ---
        const mediaGroups = new Map<
          string,
          { slot: (typeof queue.slots)[0]; dbDownload: Download | null }[]
        >()

        for (const slot of queue.slots) {
          const key = this.extractMediaKey(slot.filename)
          if (!mediaGroups.has(key)) {
            mediaGroups.set(key, [])
          }
          mediaGroups.get(key)!.push({
            slot,
            dbDownload: dbByExternalId.get(slot.nzo_id) ?? null,
          })
        }

        for (const [, entries] of mediaGroups) {
          if (entries.length <= 1) continue

          // Sort by progress descending
          entries.sort(
            (a, b) => Number.parseFloat(b.slot.percentage) - Number.parseFloat(a.slot.percentage)
          )

          // Keep the first (most progressed), delete the rest
          for (const dup of entries.slice(1)) {
            try {
              await sabnzbdService.delete(config, dup.slot.nzo_id, true)
              deleted.add(dup.slot.nzo_id)
              if (dup.dbDownload) {
                await dup.dbDownload.delete()
              }
              removed++
            } catch (err) {
              console.error(`[Deduplicate] Failed to remove SABnzbd item ${dup.slot.nzo_id}:`, err)
            }
          }
        }

        // --- Pass 2: Remove downloads for media that already has files (unless upgrading) ---
        // Check remaining SABnzbd items against library
        for (const slot of queue.slots) {
          if (deleted.has(slot.nzo_id)) continue

          const dbDownload = dbByExternalId.get(slot.nzo_id)
          if (!dbDownload) continue // Can't check without a DB record

          let hasFile = false
          let mediaType: MediaType = 'movies'
          let qualityName: string | null = null
          let profile: {
            items: QualityItem[]
            cutoff: number
            upgradeAllowed: boolean
          } | null = null

          if (dbDownload.movieId) {
            const movie = await Movie.query()
              .where('id', dbDownload.movieId)
              .preload('qualityProfile')
              .preload('movieFile')
              .first()
            if (movie) {
              hasFile = movie.hasFile
              qualityName = movie.movieFile?.quality ?? null
              profile = movie.qualityProfile ?? null
              mediaType = 'movies'
            }
          } else if (dbDownload.episodeId) {
            const episode = await Episode.query()
              .where('id', dbDownload.episodeId)
              .preload('tvShow', (q) => q.preload('qualityProfile'))
              .preload('episodeFile')
              .first()
            if (episode) {
              hasFile = episode.hasFile
              qualityName = episode.episodeFile?.quality ?? null
              profile = episode.tvShow?.qualityProfile ?? null
              mediaType = 'tv'
            }
          } else if (dbDownload.bookId) {
            const book = await Book.query()
              .where('id', dbDownload.bookId)
              .preload('author', (q) => q.preload('qualityProfile'))
              .preload('bookFile')
              .first()
            if (book) {
              hasFile = book.hasFile
              qualityName = book.bookFile?.quality ?? null
              profile = book.author?.qualityProfile ?? null
              mediaType = 'books'
            }
          }

          if (!hasFile) continue

          // Media already has a file. Keep only if it's a valid upgrade.
          if (
            profile &&
            profile.upgradeAllowed &&
            isUpgrade(qualityName, dbDownload.title, mediaType, profile.items, profile.cutoff, true)
          ) {
            continue
          }

          try {
            await sabnzbdService.delete(config, slot.nzo_id, true)
            deleted.add(slot.nzo_id)
            await dbDownload.delete()
            removed++
          } catch (err) {
            console.error(
              `[Deduplicate] Failed to remove already-downloaded item ${slot.nzo_id}:`,
              err
            )
          }
        }
      }

      // Refresh and return updated queue
      await downloadManager.refreshQueue()
      const queue = await downloadManager.getQueue()

      return response.json({
        message: `Removed ${removed} duplicate download${removed !== 1 ? 's' : ''}`,
        removed,
        queue,
      })
    } catch (error) {
      return response.badRequest({
        error: error instanceof Error ? error.message : 'Failed to deduplicate queue',
      })
    }
  }

  /**
   * Get completed/importing/failed downloads that may need user attention
   */
  async completed({ response }: HttpContext) {
    const downloads = await Download.query()
      .whereIn('status', ['completed', 'importing', 'failed'])
      .preload('downloadClient')
      .preload('album')
      .preload('movie')
      .preload('tvShow')
      .preload('episode')
      .preload('book')
      .orderBy('updatedAt', 'desc')

    return response.json(
      downloads.map((d) => ({
        id: d.id,
        title: d.title,
        status: d.status,
        size: d.sizeBytes,
        mediaType: d.mediaType,
        errorMessage: d.errorMessage,
        downloadClient: d.downloadClient?.name ?? null,
        completedAt: d.completedAt?.toISO() ?? null,
        outputPath: d.outputPath,
      }))
    )
  }

  /**
   * Get requested search task status
   */
  async requestedStatus({ response }: HttpContext) {
    const { requestedSearchTask } = await import('#services/tasks/requested_search_task')

    return response.json({
      running: requestedSearchTask.running,
      intervalMinutes: requestedSearchTask.interval,
    })
  }
}
