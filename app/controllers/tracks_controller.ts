import type { HttpContext } from '@adonisjs/core/http'
import TrackFile from '#models/track_file'
import { normalizeSongText } from '#utils/release_match'
import Track from '#models/track'
import { musicBrainzService } from '#services/metadata/musicbrainz_service'

export default class TracksController {
  async files({ response }: HttpContext) {
    const files = await TrackFile.query()
      .preload('track')
      .preload('album', (q) => q.preload('artist'))
    return response.json(
      files.map((file) => {
        const { album, track } = file
        return {
          id: file.id,
          path: file.relativePath,
          size: Number(file.sizeBytes),
          format: file.quality,
          addedAt: file.dateAdded?.toISO() ?? file.createdAt.toISO(),
          title: track?.title ?? file.relativePath.split('/').pop(),
          duration: track?.durationMs ? Math.round(track.durationMs / 1000) : null,
          artist: album.artist.name,
          album: album.title,
          albumId: album.id,
          trackId: file.trackId,
          coverUrl: album.imageUrl ?? `/api/v1/playback/artwork/${album.id}`,
        }
      })
    )
  }

  /**
   * Search MusicBrainz for tracks (recordings)
   */
  async search({ request, response }: HttpContext) {
    const query = request.input('q', '')
    const artistName = request.input('artist', '')

    if (!query || query.length < 2) {
      return response.json([])
    }

    const results = await musicBrainzService.searchTracks(query, artistName || undefined, 25)

    const groups = results.flatMap((r) => (r.albumId ? [r.albumId] : []))
    const owned = await Track.query()
      .where('hasFile', true)
      .preload('album')
      .where((q) =>
        q
          .whereIn(
            'musicbrainzId',
            results.map((r) => r.id)
          )
          .orWhereHas('album', (a) => a.whereIn('musicbrainzReleaseGroupId', groups))
      )

    return response.json(
      results.map((track) => ({
        musicbrainzId: track.id,
        title: track.title,
        artistName: track.artistName,
        artistMusicbrainzId: track.artistId,
        albumTitle: track.albumTitle,
        albumMusicbrainzId: track.albumId,
        duration: track.duration,
        inLibrary: owned.some(
          (t) =>
            t.musicbrainzId === track.id ||
            (track.albumId &&
              t.album.musicbrainzReleaseGroupId === track.albumId &&
              normalizeSongText(t.title) === normalizeSongText(track.title))
        ),
      }))
    )
  }
}
