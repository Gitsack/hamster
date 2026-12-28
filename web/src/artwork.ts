// Every piece of artwork the browser shows is loaded from Hamster itself. Remote covers go
// through the server's artwork cache so the browser never talks to TMDB, Cover Art Archive, Open Library
// or the other artwork providers, and grid tiles get small variants instead of full-size images.

export type ArtworkSize = 'thumb' | 'poster' | 'backdrop' | 'original'

/** Upstream hosts the server's artwork cache accepts (crates/artwork HOSTS, which also checks paths). */
export const artworkHosts = [
  'image.tmdb.org',
  'coverartarchive.org',
  'covers.openlibrary.org',
  'simkl.in',
  'images.justwatch.com',
  'comicvine.gamespot.com',
  'm.media-amazon.com',
  'images-na.ssl-images-amazon.com',
]

/** Intrinsic width/height for the rendered aspect, so the browser reserves space before load. */
export const artworkBox = {
  poster: { width: 342, height: 513 },
  square: { width: 250, height: 250 },
  backdrop: { width: 780, height: 439 },
  logo: { width: 92, height: 92 },
} as const

function parse(raw: string) {
  try {
    return new URL(raw)
  } catch {
    return undefined
  }
}

/** True for an absolute https URL on one of the allowlisted artwork hosts. */
export function isRemoteArtwork(raw?: string | null): boolean {
  if (!raw) return false
  const url = parse(raw)
  return (
    !!url &&
    url.protocol === 'https:' &&
    !url.username &&
    !url.password &&
    !url.port &&
    artworkHosts.includes(url.hostname)
  )
}

/** True for a TMDB image URL, the only video artwork the discovery API stores. */
export function isTmdbArtwork(raw?: string | null): boolean {
  return isRemoteArtwork(raw) && parse(raw!)!.hostname === 'image.tmdb.org'
}

/** Cover Art Archive front cover for a MusicBrainz release group. */
export function releaseGroupCover(mbid: string) {
  return 'https://coverartarchive.org/release-group/' + encodeURIComponent(mbid) + '/front-500'
}

function sameOrigin(raw: string) {
  if (raw.startsWith('//')) return false
  if (raw.startsWith('/')) return true
  const origin = typeof location === 'undefined' ? undefined : location.origin
  const url = parse(raw)
  return !!url && !!origin && url.origin === origin && /^https?:$/.test(url.protocol)
}

/**
 * The address to load artwork from. Allowlisted remote images go through the server cache,
 * same-origin paths are returned unchanged and anything else returns undefined, so callers
 * render their existing no-artwork fallback.
 */
export function artworkUrl(raw?: string | null, size: ArtworkSize = 'poster'): string | undefined {
  if (!raw) return
  const value = raw.trim()
  if (!value) return
  if (isRemoteArtwork(value))
    return '/api/v1/artwork?url=' + encodeURIComponent(parse(value)!.href) + '&size=' + size
  if (sameOrigin(value)) return value
}
