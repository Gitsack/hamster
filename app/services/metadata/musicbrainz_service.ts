import PQueue from 'p-queue'
import { cache, CACHE_TTL } from '#services/cache/cache_service'

const MUSICBRAINZ_API = 'https://musicbrainz.org/ws/2'
const USER_AGENT = 'Hamster/1.0.0 (https://github.com/hamster)'

// MusicBrainz rate limit: 1 request per second for unauthenticated users
const queue = new PQueue({ interval: 1100, intervalCap: 1 })

export interface MusicBrainzArtist {
  id: string
  name: string
  sortName: string
  disambiguation?: string
  type?: string
  country?: string
  beginDate?: string
  endDate?: string
  tags?: string[]
}

export interface MusicBrainzAlbum {
  id: string
  title: string
  artistId: string
  artistName: string
  releaseDate?: string
  primaryType?: string
  secondaryTypes?: string[]
  status?: string
  country?: string
  trackCount?: number
}

export interface MusicBrainzTrack {
  id: string
  title: string
  position: number
  length?: number
  artistId?: string
  artistName?: string
}

export interface MusicBrainzRelease {
  id: string
  title: string
  status?: string
  country?: string
  date?: string
  format?: string
  trackCount: number
  media: Array<{
    format?: string
    trackCount: number
    tracks: MusicBrainzTrack[]
  }>
}

async function fetchWithRateLimit(url: string): Promise<Response> {
  return queue.add(async () => {
    const response = await fetch(url, {
      headers: {
        'User-Agent': USER_AGENT,
        'Accept': 'application/json',
      },
    })

    if (!response.ok) {
      throw new Error(`MusicBrainz API error: ${response.status} ${response.statusText}`)
    }

    return response
  }) as Promise<Response>
}

export class MusicBrainzService {
  /**
   * Search for artists by name
   */
  async searchArtists(query: string, limit = 25): Promise<MusicBrainzArtist[]> {
    const url = `${MUSICBRAINZ_API}/artist/?query=${encodeURIComponent(query)}&limit=${limit}&fmt=json`
    const response = await fetchWithRateLimit(url)
    const data = (await response.json()) as { artists?: any[] }

    return (data.artists || []).map((artist: any) => ({
      id: artist.id,
      name: artist.name,
      sortName: artist['sort-name'],
      disambiguation: artist.disambiguation,
      type: artist.type,
      country: artist.country,
      beginDate: artist['life-span']?.begin,
      endDate: artist['life-span']?.end,
      tags: artist.tags?.map((t: any) => t.name) || [],
    }))
  }

  /**
   * Get artist details by MusicBrainz ID
   */
  async getArtist(mbid: string): Promise<MusicBrainzArtist | null> {
    const cacheKey = `mb:artist:${mbid}`
    const cached = cache.get<MusicBrainzArtist | null>(cacheKey)
    if (cached !== undefined) return cached

    const url = `${MUSICBRAINZ_API}/artist/${mbid}?inc=tags&fmt=json`

    try {
      const response = await fetchWithRateLimit(url)
      const artist = (await response.json()) as any

      const result: MusicBrainzArtist = {
        id: artist.id,
        name: artist.name,
        sortName: artist['sort-name'],
        disambiguation: artist.disambiguation,
        type: artist.type,
        country: artist.country,
        beginDate: artist['life-span']?.begin,
        endDate: artist['life-span']?.end,
        tags: artist.tags?.map((t: any) => t.name) || [],
      }
      cache.set(cacheKey, result, CACHE_TTL.METADATA)
      return result
    } catch (error) {
      console.error(`Failed to get artist ${mbid}:`, error)
      return null
    }
  }

  /** Look up just the selected group, including songs from compilations. */
  async getReleaseGroup(id: string): Promise<MusicBrainzAlbum | null> {
    return cache.getOrSet(`mb:group:${id}`, CACHE_TTL.METADATA, async () => {
      const response = await fetchWithRateLimit(
        `${MUSICBRAINZ_API}/release-group/${id}?inc=artist-credits&fmt=json`
      )
      const group = (await response.json()) as any
      if (!group.id) return null
      return {
        id: group.id,
        title: group.title,
        artistId: group['artist-credit']?.[0]?.artist?.id ?? '',
        artistName: group['artist-credit']?.[0]?.name ?? '',
        primaryType: group['primary-type'],
        secondaryTypes: group['secondary-types'] ?? [],
        releaseDate: group['first-release-date'],
      }
    })
  }

  /**
   * Get all release groups (albums) for an artist
   */
  async getArtistAlbums(artistMbid: string): Promise<MusicBrainzAlbum[]> {
    const albums: MusicBrainzAlbum[] = []
    let offset = 0
    const limit = 100

    while (true) {
      const url = `${MUSICBRAINZ_API}/release-group?artist=${artistMbid}&limit=${limit}&offset=${offset}&fmt=json`
      const response = await fetchWithRateLimit(url)
      const data = (await response.json()) as { 'release-groups'?: any[] }

      const releaseGroups = data['release-groups'] || []
      if (releaseGroups.length === 0) break

      for (const rg of releaseGroups) {
        albums.push({
          id: rg.id,
          title: rg.title,
          artistId: artistMbid,
          artistName: rg['artist-credit']?.[0]?.name || '',
          releaseDate: rg['first-release-date'],
          primaryType: rg['primary-type'],
          secondaryTypes: rg['secondary-types'] || [],
          status: undefined,
          country: undefined,
        })
      }

      if (releaseGroups.length < limit) break
      offset += limit
    }

    return albums
  }

  /**
   * Get releases for a release group (album)
   */
  async getAlbumReleases(releaseGroupMbid: string): Promise<MusicBrainzRelease[]> {
    return cache.getOrSet(`mb:releases:${releaseGroupMbid}`, CACHE_TTL.METADATA, async () => {
      const url = `${MUSICBRAINZ_API}/release?release-group=${releaseGroupMbid}&inc=recordings+media&fmt=json`
      const response = await fetchWithRateLimit(url)
      const data = (await response.json()) as { releases?: any[] }

      return (data.releases || []).map((release: any) => ({
        id: release.id,
        title: release.title,
        status: release.status,
        country: release.country,
        date: release.date,
        format: release.media?.[0]?.format,
        trackCount:
          release.media?.reduce((sum: number, m: any) => sum + (m['track-count'] || 0), 0) || 0,
        media: (release.media || []).map((medium: any) => ({
          format: medium.format,
          trackCount: medium['track-count'] || 0,
          tracks: (medium.tracks || []).map((track: any) => ({
            id: track.id,
            title: track.title,
            position: track.position,
            length: track.length,
            artistId: track['artist-credit']?.[0]?.artist?.id,
            artistName: track['artist-credit']?.[0]?.name,
          })),
        })),
      }))
    })
  }

  /**
   * Search for albums by name
   */
  async searchAlbums(query: string, artistName?: string, limit = 25): Promise<MusicBrainzAlbum[]> {
    let searchQuery = query
    if (artistName) {
      searchQuery = `${query} AND artist:${artistName}`
    }

    const url = `${MUSICBRAINZ_API}/release-group/?query=${encodeURIComponent(searchQuery)}&limit=${limit}&fmt=json`
    const response = await fetchWithRateLimit(url)
    const data = (await response.json()) as { 'release-groups'?: any[] }

    return (data['release-groups'] || []).map((rg: any) => ({
      id: rg.id,
      title: rg.title,
      artistId: rg['artist-credit']?.[0]?.artist?.id || '',
      artistName: rg['artist-credit']?.[0]?.name || '',
      releaseDate: rg['first-release-date'],
      primaryType: rg['primary-type'],
      secondaryTypes: rg['secondary-types'] || [],
    }))
  }

  /**
   * Search for tracks (recordings) by name
   */
  async searchTracks(
    query: string,
    artistName?: string,
    limit = 25
  ): Promise<
    Array<{
      id: string
      title: string
      artistId: string
      artistName: string
      albumTitle?: string
      albumId?: string
      duration?: number
    }>
  > {
    let searchQuery = query
    if (artistName) {
      searchQuery = `${query} AND artist:${artistName}`
    }

    const url = `${MUSICBRAINZ_API}/recording/?query=${encodeURIComponent(searchQuery)}&limit=${limit}&fmt=json`
    const response = await fetchWithRateLimit(url)
    const data = (await response.json()) as { recordings?: any[] }

    return (data.recordings || []).map((recording: any) => {
      const releases = (recording.releases ?? []).filter((r: any) => r['release-group']?.id)
      const release =
        releases.find((r: any) => r['release-group']['primary-type'] === 'Single') ?? releases[0]
      return {
        id: recording.id,
        title: recording.title,
        artistId: recording['artist-credit']?.[0]?.artist?.id || '',
        artistName: recording['artist-credit']?.[0]?.name || '',
        albumTitle: release?.['release-group']?.title ?? release?.title,
        albumId: release?.['release-group']?.id,
        duration: recording.length ? Math.round(recording.length / 1000) : undefined,
      }
    })
  }
}

export const musicBrainzService = new MusicBrainzService()
