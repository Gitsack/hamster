import type { HttpContext } from '@adonisjs/core/http'
import Album from '#models/album'
import Artist from '#models/artist'
import { isTrackRelease, normalizeSongText } from '#utils/release_match'
import RootFolder from '#models/root_folder'
import Track from '#models/track'
import TrackFile from '#models/track_file'
import vine from '@vinejs/vine'
import { musicBrainzService } from '#services/metadata/musicbrainz_service'
import { coverArtService } from '#services/metadata/cover_art_service'
import { DateTime } from 'luxon'
import { libraryCleanupService } from '#services/library/library_cleanup_service'
import * as fs from 'node:fs/promises'
import * as path from 'node:path'

const addAlbumValidator = vine.compile(
  vine.object({
    musicbrainzId: vine.string().uuid().optional(), // Unreleased recordings have no group
    artistMusicbrainzId: vine.string(),
    rootFolderId: vine.string().optional(),
    qualityProfileId: vine.string(),
    requested: vine.boolean().optional(),
    searchForAlbum: vine.boolean().optional(),
    song: vine
      .object({ id: vine.string().uuid(), title: vine.string().trim().minLength(1).maxLength(500) })
      .optional(),
  })
)

const updateAlbumValidator = vine.compile(
  vine.object({
    requested: vine.boolean().optional(),
    anyReleaseOk: vine.boolean().optional(),
  })
)

export default class AlbumsController {
  /**
   * List all albums (optionally filtered by artist)
   */
  async index({ request, response }: HttpContext) {
    const artistId = request.input('artistId')

    const query = Album.query().preload('artist').orderBy('releaseDate', 'desc')

    if (artistId) {
      query.where('artistId', artistId)
    }

    const albums = await query

    // Get track counts for each album
    const albumsWithCounts = await Promise.all(
      albums.map(async (album) => {
        const trackCount = await Track.query().where('albumId', album.id).count('* as total')
        const fileCount = await Track.query()
          .where('albumId', album.id)
          .where('hasFile', true)
          .count('* as total')

        return {
          id: album.id,
          title: album.title,
          artistId: album.artistId,
          artistName: album.artist?.name,
          musicbrainzId: album.musicbrainzId,
          releaseDate: album.releaseDate?.toISODate(),
          albumType: album.albumType,
          secondaryTypes: album.secondaryTypes,
          imageUrl: album.imageUrl,
          requested: album.requested,
          trackCount: Number((trackCount[0].$extras as { total: string }).total) || 0,
          fileCount: Number((fileCount[0].$extras as { total: string }).total) || 0,
        }
      })
    )

    return response.json(albumsWithCounts)
  }

  /**
   * Add a specific album to the library
   * Creates the artist if not exists, then adds only the selected album
   */
  async store({ request, response }: HttpContext) {
    const data = await request.validateUsing(addAlbumValidator)

    // The album may already be known from its artist's discography. Requesting
    // it then just flips the flag; only an album already requested is a conflict.
    if (!data.musicbrainzId && !data.song)
      return response.badRequest({ error: 'Album ID required' })
    const existingAlbum = data.musicbrainzId
      ? await Album.findBy('musicbrainzReleaseGroupId', data.musicbrainzId)
      : null
    if (existingAlbum && data.song) {
      return this.downloadSong(existingAlbum, data.song, response)
    }
    if (existingAlbum) {
      if (existingAlbum.requested || data.requested === false) {
        return response.conflict({ error: 'Album already exists in library', id: existingAlbum.id })
      }
      existingAlbum.requested = true
      await existingAlbum.save()
      await existingAlbum.load('artist')
      if (data.searchForAlbum) {
        this.searchAndGrabAlbum(existingAlbum).catch((error) => {
          console.error(`Failed to search for album ${existingAlbum.id}:`, error)
        })
      }
      return response.json({
        id: existingAlbum.id,
        title: existingAlbum.title,
        artistId: existingAlbum.artistId,
        artistName: existingAlbum.artist.name,
        requested: true,
      })
    }

    // Find or create the artist
    let artist = await Artist.findBy('musicbrainzId', data.artistMusicbrainzId)

    if (!artist) {
      // Fetch artist metadata from MusicBrainz
      const mbArtist = await musicBrainzService.getArtist(data.artistMusicbrainzId)
      if (!mbArtist) {
        return response.notFound({ error: 'Artist not found on MusicBrainz' })
      }

      // The artist is only a container for the album being added
      artist = await Artist.create({
        musicbrainzId: data.artistMusicbrainzId,
        name: mbArtist.name,
        sortName: mbArtist.sortName,
        disambiguation: mbArtist.disambiguation || null,
        status: mbArtist.endDate ? 'ended' : 'continuing',
        artistType: mbArtist.type || null,
        country: mbArtist.country || null,
        formedAt: mbArtist.beginDate ? DateTime.fromISO(mbArtist.beginDate) : null,
        endedAt: mbArtist.endDate ? DateTime.fromISO(mbArtist.endDate) : null,
        monitored: false, // Not monitoring artist - only specific albums were added
        qualityProfileId: data.qualityProfileId,
        rootFolderId: data.rootFolderId,
        addedAt: DateTime.now(),
      })
    }

    if (!data.musicbrainzId && data.song) {
      // A standalone recording still needs a container for naming and playback.
      const existing = await Track.query()
        .where('musicbrainzId', data.song.id)
        .whereHas('album', (q) => q.where('artistId', artist.id))
        .preload('album')
        .first()
      const single =
        existing?.album ??
        (await Album.create({
          title: data.song.title,
          artistId: artist.id,
          albumType: 'single',
          requested: false,
          monitored: false,
        }))
      const track =
        existing ??
        (await Track.create({
          albumId: single.id,
          musicbrainzId: data.song.id,
          title: data.song.title,
          discNumber: 1,
          trackNumber: 1,
          hasFile: false,
        }))
      await single.load('artist')
      return this.queueDownload(single, response, track)
    }

    const mbAlbum = await musicBrainzService.getReleaseGroup(data.musicbrainzId!)
    if (!mbAlbum) {
      return response.notFound({ error: 'Album not found on MusicBrainz' })
    }

    // Map primary type to our album type
    const albumType = this.mapAlbumType(mbAlbum.primaryType)

    // Get cover art URL
    const coverUrl = coverArtService.getFrontCoverUrl(mbAlbum.id, '500')

    // Create the album
    const album = await Album.create({
      artistId: artist.id,
      musicbrainzReleaseGroupId: mbAlbum.id,
      title: mbAlbum.title,
      albumType,
      secondaryTypes: mbAlbum.secondaryTypes || [],
      releaseDate: mbAlbum.releaseDate ? DateTime.fromISO(mbAlbum.releaseDate) : null,
      imageUrl: coverUrl,
      requested: data.song ? false : (data.requested ?? true),
      anyReleaseOk: true,
    })

    if (data.song) return this.downloadSong(album, data.song, response)
    await this.fetchAlbumTracks(album)

    // Optionally search for the album and trigger download
    if (data.searchForAlbum) {
      this.searchAndGrabAlbum(album).catch((error) => {
        console.error(`Failed to search for album ${album.id}:`, error)
      })
    }

    return response.created({
      id: album.id,
      title: album.title,
      artistId: artist.id,
      artistName: artist.name,
      requested: album.requested,
    })
  }

  private async downloadSong(
    album: Album,
    song: { id: string; title: string },
    response: HttpContext['response']
  ) {
    await album.load('artist')
    let tracks = await Track.query().where('albumId', album.id)
    if (!tracks.length) {
      await this.fetchAlbumTracks(album)
      tracks = await Track.query().where('albumId', album.id)
    }
    // MusicBrainz recording searches and release tracklists expose different IDs.
    const candidates = tracks.filter(
      (t) => normalizeSongText(t.title) === normalizeSongText(song.title)
    )
    const track =
      tracks.find((t) => t.musicbrainzId === song.id) ??
      (candidates.length === 1 ? candidates[0] : null)
    if (!track)
      return response.notFound({
        error:
          'Could not identify this song on the release. Choose a track from the album listing.',
      })
    return this.queueDownload(album, response, track)
  }

  /**
   * Fetch and create tracks for an album from MusicBrainz
   */
  private async fetchAlbumTracks(album: Album): Promise<void> {
    if (!album.musicbrainzReleaseGroupId) return

    try {
      const releases = await musicBrainzService.getAlbumReleases(album.musicbrainzReleaseGroupId)

      if (releases.length === 0) return

      // Use the release with the most tracks (usually the most complete one)
      const release = releases.reduce((best, current) =>
        current.trackCount > best.trackCount ? current : best
      )

      // Store the release ID for future reference
      if (!album.musicbrainzId) {
        album.musicbrainzId = release.id
        await album.save()
      }

      // Get existing tracks for this album
      const existingTracks = await Track.query().where('albumId', album.id)

      // Extract tracks from all media (discs)
      let discNumber = 1
      for (const medium of release.media) {
        for (const mbTrack of medium.tracks) {
          // Try to find existing track by disc number + track number
          const existingByNumber = existingTracks.find(
            (t) => t.discNumber === discNumber && t.trackNumber === mbTrack.position
          )

          // Or by title if no exact position match (case-insensitive)
          const existingByTitle =
            existingByNumber ||
            existingTracks.find(
              (t) => !t.musicbrainzId && t.title.toLowerCase() === mbTrack.title.toLowerCase()
            )

          const existing = existingByNumber || existingByTitle

          if (existing) {
            // Update existing track with MusicBrainz data
            existing.merge({
              musicbrainzId: mbTrack.id,
              title: mbTrack.title, // Use MusicBrainz title (usually more accurate)
              trackNumber: mbTrack.position,
              discNumber: discNumber,
              durationMs: mbTrack.length || existing.durationMs,
            })
            await existing.save()
          } else {
            // Create new track only if no match found
            await Track.create({
              albumId: album.id,
              musicbrainzId: mbTrack.id,
              title: mbTrack.title,
              trackNumber: mbTrack.position,
              discNumber: discNumber,
              durationMs: mbTrack.length || null,
              hasFile: false,
            })
          }
        }
        discNumber++
      }
    } catch (error) {
      console.error(`Failed to fetch tracks for album ${album.id}:`, error)
    }
  }

  /**
   * Search indexers for an album and grab the best result
   */
  private async searchAndGrabAlbum(album: Album): Promise<void> {
    const { requestedSearchTask } = await import('#services/tasks/requested_search_task')
    const result = await requestedSearchTask.searchSingleAlbum(album.id)
    if (!result.grabbed && result.error) {
      console.log(`No release grabbed for album ${album.title}: ${result.error}`)
    }
  }

  private mapAlbumType(
    primaryType?: string
  ): 'album' | 'ep' | 'single' | 'compilation' | 'live' | 'remix' | 'other' {
    switch (primaryType?.toLowerCase()) {
      case 'album':
        return 'album'
      case 'ep':
        return 'ep'
      case 'single':
        return 'single'
      case 'compilation':
        return 'compilation'
      case 'live':
        return 'live'
      case 'remix':
        return 'remix'
      default:
        return 'other'
    }
  }

  /**
   * Get album details with tracks
   */
  async show({ params, response }: HttpContext) {
    let album = await Album.query()
      .where('id', params.id)
      .preload('artist', (query) => {
        query.preload('qualityProfile').preload('rootFolder')
      })
      .preload('tracks', (trackQuery) => {
        trackQuery.orderBy('discNumber', 'asc').orderBy('trackNumber', 'asc')
      })
      .preload('trackFiles')
      .first()

    if (!album) {
      return response.notFound({ error: 'Album not found' })
    }

    // Lazy-load tracks from MusicBrainz if album has none
    if (album.tracks.length === 0 && album.musicbrainzReleaseGroupId) {
      await this.fetchAlbumTracks(album)
      // Reload tracks after fetching
      album = await Album.query()
        .where('id', params.id)
        .preload('artist', (query) => {
          query.preload('qualityProfile').preload('rootFolder')
        })
        .preload('tracks', (trackQuery) => {
          trackQuery.orderBy('discNumber', 'asc').orderBy('trackNumber', 'asc')
        })
        .preload('trackFiles')
        .firstOrFail()
    }

    return response.json({
      id: album.id,
      title: album.title,
      artistId: album.artistId,
      artistName: album.artist?.name,
      qualityProfile: album.artist?.qualityProfile
        ? { name: album.artist.qualityProfile.name }
        : null,
      rootFolder: album.artist?.rootFolder ? { path: album.artist.rootFolder.path } : null,
      musicbrainzId: album.musicbrainzId,
      musicbrainzReleaseGroupId: album.musicbrainzReleaseGroupId,
      overview: album.overview,
      releaseDate: album.releaseDate?.toISODate(),
      albumType: album.albumType,
      secondaryTypes: album.secondaryTypes,
      imageUrl:
        album.imageUrl ?? (album.trackFiles.length ? `/api/v1/playback/artwork/${album.id}` : null),
      requested: album.requested,
      anyReleaseOk: album.anyReleaseOk,
      tracks: album.tracks.map((track) => ({
        id: track.id,
        title: track.title,
        discNumber: track.discNumber,
        trackNumber: track.trackNumber,
        durationMs: track.durationMs,
        hasFile: track.hasFile,
        trackFileId: track.trackFileId,
      })),
      trackFiles: album.trackFiles.map((file) => ({
        id: file.id,
        path: file.relativePath,
        size: file.sizeBytes,
        quality: file.quality,
        format: file.mediaInfo?.codec,
        bitrate: file.mediaInfo?.bitrate,
        downloadUrl: `/api/v1/files/tracks/${file.id}/download`,
      })),
    })
  }

  /**
   * Update album settings
   */
  async update({ params, request, response }: HttpContext) {
    const album = await Album.find(params.id)
    if (!album) {
      return response.notFound({ error: 'Album not found' })
    }

    const data = await request.validateUsing(updateAlbumValidator)

    // Unrequesting marks the album unwanted; it does not remove it. Albums come
    // from the artist's discography, so deleting the row made the album vanish
    // and left it un-re-requestable until the artist's metadata was refreshed.
    // Removal has its own endpoint (destroy).

    const newlyRequested = data.requested === true && !album.requested

    album.merge({
      requested: data.requested ?? album.requested,
      anyReleaseOk: data.anyReleaseOk ?? album.anyReleaseOk,
    })
    await album.save()

    // Requesting searches straight away, like requesting a movie; the
    // scheduled search would otherwise leave it waiting for the next run.
    if (newlyRequested) {
      this.searchAndGrabAlbum(album).catch((error) => {
        console.error(`Failed to search for album ${album.id}:`, error)
      })
    }

    return response.json({
      id: album.id,
      title: album.title,
      requested: album.requested,
      anyReleaseOk: album.anyReleaseOk,
    })
  }

  /**
   * Get requested (missing) albums
   */
  async requested({ request, response }: HttpContext) {
    const page = request.input('page', 1)
    const limit = request.input('limit', 50)

    // Get albums that are requested but have no track files
    const albums = await Album.query()
      .where('requested', true)
      .whereDoesntHave('trackFiles', () => {})
      .preload('artist')
      .orderBy('releaseDate', 'desc')
      .paginate(page, limit)

    const albumsWithCounts = await Promise.all(
      albums.all().map(async (album) => {
        const trackCount = await Track.query().where('albumId', album.id).count('* as total')

        return {
          id: album.id,
          title: album.title,
          artistId: album.artistId,
          artistName: album.artist?.name,
          musicbrainzId: album.musicbrainzId,
          releaseDate: album.releaseDate?.toISODate(),
          albumType: album.albumType,
          imageUrl: album.imageUrl,
          trackCount: Number((trackCount[0].$extras as { total: string }).total) || 0,
        }
      })
    )

    return response.json({
      data: albumsWithCounts,
      meta: {
        total: albums.total,
        perPage: albums.perPage,
        currentPage: albums.currentPage,
        lastPage: albums.lastPage,
      },
    })
  }

  /**
   * Search for releases on indexers for this album
   */
  async searchReleases({ params, request, response }: HttpContext) {
    const album = await Album.query().where('id', params.id).preload('artist').first()

    if (!album) {
      return response.notFound({ error: 'Album not found' })
    }

    // Import indexer manager
    const { indexerManager } = await import('#services/indexers/indexer_manager')

    const results = await indexerManager.search({
      artist: album.artist?.name,
      album: album.title,
      year: album.releaseDate?.year,
      limit: Math.min(Number(request.input('limit', 100)) || 100, 100),
    })

    const { annotateReleases, sortAnnotated } = await import('#services/quality/release_annotator')
    const { default: QualityProfile } = await import('#models/quality_profile')
    const profile = album.artist?.qualityProfileId
      ? await QualityProfile.find(album.artist.qualityProfileId)
      : null

    // A plain array, matching every other /releases endpoint. This used to
    // return the raw {results, skippedIndexers} envelope, which the page read
    // as `searchResults.length` — always undefined, so manual album search
    // rendered nothing no matter what the indexers found.
    // Everything is shown so a person can still override, but anything that is
    // not this album alone is marked rejected and sorts below the real matches.
    const { isAlbumRelease } = await import('#utils/release_match')
    const releases = await annotateReleases(results.results, 'music', profile)
    const annotated = releases.map((r) =>
      isAlbumRelease(String(r.title), album.artist?.name, album.title)
        ? r
        : {
            ...r,
            accepted: false,
            rejections: [
              'Not this album (discography, collection or other title)',
              ...r.rejections,
            ],
          }
    )
    return response.json(sortAnnotated(annotated))
  }

  /**
   * Get file details for an album
   */
  async files({ params, response }: HttpContext) {
    const album = await Album.find(params.id)
    if (!album) {
      return response.notFound({ error: 'Album not found' })
    }

    const files = await TrackFile.query()
      .where('albumId', params.id)
      .preload('track')
      .orderBy('relativePath', 'asc')

    return response.json(
      files.map((file) => ({
        id: file.id,
        path: file.relativePath,
        relativePath: file.relativePath,
        size: file.sizeBytes,
        quality: file.quality,
        format: file.mediaInfo?.codec,
        bitrate: file.mediaInfo?.bitrate,
        sampleRate: file.mediaInfo?.sampleRate,
        channels: file.mediaInfo?.channels,
        track: file.track
          ? {
              id: file.track.id,
              title: file.track.title,
              discNumber: file.track.discNumber,
              trackNumber: file.track.trackNumber,
            }
          : null,
      }))
    )
  }

  /**
   * Search and grab the best release for an album
   */
  async searchAndDownload({ params, request, response }: HttpContext) {
    const album = await Album.query().where('id', params.id).preload('artist').first()

    if (!album) {
      return response.notFound({ error: 'Album not found' })
    }

    const trackId = request.qs().trackId
    if (trackId === undefined) return this.queueDownload(album, response)
    if (
      typeof trackId !== 'string' ||
      !/^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/i.test(trackId)
    ) {
      return response.badRequest({ error: 'Invalid track ID' })
    }
    const track = await Track.query().where('albumId', album.id).where('id', trackId).first()
    if (!track) return response.notFound({ error: 'Track not found on this album' })
    return this.queueDownload(album, response, track)
  }

  private async queueDownload(album: Album, response: HttpContext['response'], track?: Track) {
    if (track?.hasFile) return response.conflict({ error: 'Song already downloaded' })
    if (!album.artist.rootFolderId) {
      const folder = await RootFolder.query().where('mediaType', 'music').first()
      if (!folder)
        return response.badRequest({
          error: 'Add a music root folder in Settings before downloading.',
        })
      album.artist.rootFolderId = folder.id
      await album.artist.save()
    }
    const { default: Download } = await import('#models/download')
    const active = await Download.query()
      .where('albumId', album.id)
      .whereIn('status', ['queued', 'downloading', 'paused', 'importing'])
    if (active.some((d) => !track || !d.nzbInfo?.trackId || d.nzbInfo.trackId === track.id)) {
      return response.conflict({ error: 'A download is already active for this selection.' })
    }
    let searchQuery: {
      artist?: string
      album?: string
      track?: string
      year?: number
      limit: number
    }

    if (track) {
      searchQuery = {
        artist: album.artist?.name,
        track: track.title,
        limit: 25,
      }
    } else {
      // Search for full album
      searchQuery = {
        artist: album.artist?.name,
        album: album.title,
        year: album.releaseDate?.year,
        limit: 25,
      }
    }

    try {
      const { indexerManager } = await import('#services/indexers/indexer_manager')
      const { downloadManager } = await import('#services/download_clients/download_manager')

      const { results } = await indexerManager.search(searchQuery)

      if (results.length === 0) {
        const { default: Indexer } = await import('#models/indexer')
        const { default: ProwlarrConfig } = await import('#models/prowlarr_config')
        const directIndexers = await Indexer.query().where('enabled', true)
        const prowlarrConfig = await ProwlarrConfig.query().where('syncEnabled', true).first()
        const indexerNames = directIndexers.map((i) => i.name)
        if (prowlarrConfig) indexerNames.unshift('Prowlarr')

        const searchType = track ? 'track' : 'album'
        return response.notFound({
          error: `No releases found for this ${searchType}`,
          details: {
            indexersSearched: indexerNames,
            totalResults: 0,
          },
        })
      }

      const { requestedSearchTask } = await import('#services/tasks/requested_search_task')
      let matches = track
        ? results.filter(
            (r) =>
              (!r.mediaType || r.mediaType === 'music' || r.mediaType === 'other') &&
              isTrackRelease(r.title, album.artist.name, track.title)
          )
        : results
      if (
        track &&
        album.albumType !== 'single' &&
        normalizeSongText(album.title) === normalizeSongText(track.title)
      ) {
        // A title track is otherwise indistinguishable from the entire record.
        const singles = matches.filter((r) =>
          /\b(single|cds|websingle)\b/i.test(normalizeSongText(r.title))
        )
        if (!singles.length)
          return response.notFound({
            error: 'This song shares the album title. No release was marked as a single.',
          })
        matches = singles
      }
      if (!matches.length)
        return response.notFound({
          error: 'No single matched this artist and song. No album was queued.',
        })
      const selection = await requestedSearchTask.selectBestReleaseForAlbum(album, matches, {
        titleCheck: !track,
      })
      const bestResult = selection.release

      if (!bestResult) {
        return response.notFound({
          error: selection.reason ?? 'No release matched this album and its quality profile',
        })
      }

      const download = await downloadManager.grab({
        title: bestResult.title,
        downloadUrl: bestResult.downloadUrl,
        size: bestResult.size,
        albumId: album.id,
        trackId: track?.id,
        indexerId: bestResult.indexerId,
        indexerName: bestResult.indexer,
        guid: bestResult.id,
      })

      return response.created({
        id: download.id,
        title: download.title,
        status: download.status,
        release: {
          title: bestResult.title,
          indexer: bestResult.indexer,
          size: bestResult.size,
        },
      })
    } catch (error) {
      return response.badRequest({
        error: error instanceof Error ? error.message : 'Failed to search and download',
      })
    }
  }

  /**
   * Get tracks for an album by MusicBrainz ID (for search exploration)
   */
  async tracksByMbid({ params, response }: HttpContext) {
    const mbid = params.mbid

    try {
      // Get releases for this release group
      const releases = await musicBrainzService.getAlbumReleases(mbid)

      if (releases.length === 0) {
        return response.json([])
      }

      // Use the first release with the most tracks
      const bestRelease = releases.reduce((best, current) =>
        current.trackCount > best.trackCount ? current : best
      )

      // Flatten tracks from all media
      const tracks: Array<{
        musicbrainzId: string
        title: string
        position: number
        duration?: number
        artistName?: string
      }> = []

      for (const medium of bestRelease.media) {
        for (const track of medium.tracks) {
          tracks.push({
            musicbrainzId: track.id,
            title: track.title,
            position: track.position,
            duration: track.length ? Math.round(track.length / 1000) : undefined, // Convert ms to seconds
            artistName: track.artistName,
          })
        }
      }

      return response.json(tracks)
    } catch (error) {
      console.error(`Failed to get tracks for album ${mbid}:`, error)
      return response.json([])
    }
  }

  /**
   * Search MusicBrainz for albums (for adding new albums)
   */
  async search({ request, response }: HttpContext) {
    const query = request.input('q', '')
    const artistName = request.input('artist', '')

    if (!query || query.length < 2) {
      return response.json([])
    }

    const results = await musicBrainzService.searchAlbums(query, artistName || undefined, 25)

    // Check which albums are already in the library
    const existingMbIds = await Album.query()
      .whereIn(
        'musicbrainzReleaseGroupId',
        results.map((r) => r.id)
      )
      .where((q) => q.where('requested', true).orWhereHas('trackFiles', () => {}))
      .select('musicbrainzReleaseGroupId')

    const existingSet = new Set(existingMbIds.map((a) => a.musicbrainzReleaseGroupId))

    return response.json(
      results.map((album) => ({
        musicbrainzId: album.id,
        title: album.title,
        artistName: album.artistName,
        artistMusicbrainzId: album.artistId,
        releaseDate: album.releaseDate,
        type: album.primaryType,
        inLibrary: existingSet.has(album.id),
      }))
    )
  }

  /**
   * Trigger immediate search for an album
   */
  async searchNow({ params, response }: HttpContext) {
    const album = await Album.find(params.id)
    if (!album) {
      return response.notFound({ error: 'Album not found' })
    }

    try {
      const { requestedSearchTask } = await import('#services/tasks/requested_search_task')
      const result = await requestedSearchTask.searchSingleAlbum(album.id)
      return response.json({
        found: result.found,
        grabbed: result.grabbed,
        error: result.error,
      })
    } catch (error) {
      return response.internalServerError({
        error: error instanceof Error ? error.message : 'Search failed',
      })
    }
  }

  /**
   * Enrich an album that doesn't have a MusicBrainz ID by searching and linking
   */
  async enrich({ params, response }: HttpContext) {
    const album = await Album.query().where('id', params.id).preload('artist').first()
    if (!album) {
      return response.notFound({ error: 'Album not found' })
    }

    if (album.musicbrainzId) {
      return response.badRequest({
        error: 'Album already has a MusicBrainz ID',
      })
    }

    // Search MusicBrainz for this album
    const artistName = album.artist?.name || ''
    const results = await musicBrainzService.searchAlbums(album.title, artistName, 10)

    if (results.length === 0) {
      return response.json({
        id: album.id,
        title: album.title,
        enriched: false,
        message: 'No matching album found on MusicBrainz',
      })
    }

    // Find best match (exact title match preferred)
    const exactMatch = results.find((r) => r.title.toLowerCase() === album.title.toLowerCase())
    const best = exactMatch || results[0]

    // Update album with MusicBrainz data
    album.merge({
      musicbrainzId: best.id,
      musicbrainzReleaseGroupId: best.id,
      albumType: (best.primaryType?.toLowerCase() as any) || album.albumType || 'album',
    })

    if (best.releaseDate && !album.releaseDate) {
      album.releaseDate = DateTime.fromISO(best.releaseDate)
    }

    // Try to get cover art
    if (!album.imageUrl && best.id) {
      const imageUrl = await coverArtService.getVerifiedCoverUrl(best.id, '500')
      if (imageUrl) {
        album.imageUrl = imageUrl
      }
    }

    await album.save()

    // Fetch track listing from MusicBrainz
    await this.fetchAlbumTracks(album)

    return response.json({
      id: album.id,
      title: album.title,
      musicbrainzId: album.musicbrainzId,
      enriched: true,
    })
  }

  /**
   * Delete an album from the library, optionally deleting files from disk
   */
  async destroy({ params, request, response }: HttpContext) {
    const album = await Album.query()
      .where('id', params.id)
      .preload('artist', (query) => query.preload('rootFolder'))
      .preload('trackFiles')
      .first()

    if (!album) {
      return response.notFound({ error: 'Album not found' })
    }

    const deleteFile = request.input('deleteFile') === 'true'
    let filesDeleted = false
    const artistId = album.artistId

    if (deleteFile && album.trackFiles.length > 0 && album.artist?.rootFolder) {
      const rootPath = album.artist.rootFolder.path
      const foldersToCheck = new Set<string>()

      for (const trackFile of album.trackFiles) {
        const absolutePath = path.join(rootPath, trackFile.relativePath)
        foldersToCheck.add(path.dirname(absolutePath))

        try {
          await fs.unlink(absolutePath)
          console.log(`[AlbumsController] Deleted track file: ${absolutePath}`)
        } catch (error) {
          console.error(`[AlbumsController] Failed to delete file: ${absolutePath}`, error)
        }
      }

      // Try to remove empty folders (deepest first)
      const sortedFolders = [...foldersToCheck].sort((a, b) => b.length - a.length)
      for (const folder of sortedFolders) {
        try {
          const remainingFiles = await fs.readdir(folder)
          if (remainingFiles.length === 0) {
            await fs.rmdir(folder)
            console.log(`[AlbumsController] Removed empty folder: ${folder}`)
          }
        } catch {
          // Folder might not be empty or other error, ignore
        }
      }

      // Delete all TrackFile records
      await TrackFile.query().where('albumId', album.id).delete()
      filesDeleted = true
    }

    await album.delete()

    // Check if artist should be removed
    await libraryCleanupService.removeArtistIfEmpty(artistId)

    return response.json({ id: album.id, deleted: true, filesDeleted })
  }

  /**
   * Delete only the files for an album (album record stays in library)
   */
  async deleteFile({ params, response }: HttpContext) {
    const album = await Album.query()
      .where('id', params.id)
      .preload('artist', (query) => query.preload('rootFolder'))
      .preload('trackFiles')
      .first()

    if (!album) {
      return response.notFound({ error: 'Album not found' })
    }

    if (album.trackFiles.length === 0) {
      return response.notFound({ error: 'Album has no files' })
    }

    if (!album.artist?.rootFolder) {
      return response.badRequest({ error: 'Artist has no root folder configured' })
    }

    const rootPath = album.artist.rootFolder.path
    const foldersToCheck = new Set<string>()

    for (const trackFile of album.trackFiles) {
      const absolutePath = path.join(rootPath, trackFile.relativePath)
      foldersToCheck.add(path.dirname(absolutePath))

      try {
        await fs.unlink(absolutePath)
        console.log(`[AlbumsController] Deleted track file: ${absolutePath}`)
      } catch (error) {
        console.error(`[AlbumsController] Failed to delete file: ${absolutePath}`, error)
      }
    }

    // Try to remove empty folders (deepest first)
    const sortedFolders = [...foldersToCheck].sort((a, b) => b.length - a.length)
    for (const folder of sortedFolders) {
      try {
        const remainingFiles = await fs.readdir(folder)
        if (remainingFiles.length === 0) {
          await fs.rmdir(folder)
          console.log(`[AlbumsController] Removed empty folder: ${folder}`)
        }
      } catch {
        // Folder might not be empty or other error, ignore
      }
    }

    // Delete all TrackFile records
    await TrackFile.query().where('albumId', album.id).delete()

    return response.json({
      id: album.id,
      filesDeleted: true,
      message: 'Album files deleted. Album remains in library.',
    })
  }
}
