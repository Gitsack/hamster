import { formatDate } from './formatDate.ts'
import { enumLabel } from './labels.ts'
import type { Section, LibraryItem, ItemDetail, DetailRow } from './types'
import { isSeries, issueLabel, kindNames } from './kinds.ts'
import { readable } from './reader.ts'

// Keep the existing API names at the boundary. The collection and detail views
// both use the same presentation model, including on direct links.
type Release = {
  id: string
  title: string
  year?: number | null
  imageUrl?: string | null
  coverUrl?: string | null
  releaseDate?: string | null
  hasFile?: boolean
  fileCount?: number
  requested?: boolean
  seriesName?: string | null
  seriesPosition?: number | string | null
  kind?: string
  file?: Pick<FileInfo, 'id' | 'path'> | null
}
type Episode = {
  id?: string
  requested?: boolean
  stillUrl?: string | null
  overview?: string | null
  downloading?: boolean
  episodeFileId?: string | null
  episodeNumber: number
  title: string | null
  airDate?: string | null
  daysUntil?: number | null
  runtime?: number | null
  hasFile: boolean
}
type Track = {
  id?: string
  title: string
  trackNumber: number
  discNumber: number
  durationMs?: number | null
  hasFile: boolean
  trackFileId?: string | null
}
type FileInfo = {
  id: string
  path: string
  size: string | number
  format?: string | null
  addedAt?: string
}
export type RecordData = Partial<Omit<LibraryItem, 'id'>> & {
  id: string
  name?: string
  qualityProfile?: string | { name?: string } | null
  firstAired?: string | null
  releaseDate?: string | null
  network?: string | null
  seasonCount?: number
  episodeCount?: number
  downloadedEpisodeCount?: number
  seasons?: { posterUrl?: string | null; seasonNumber: number; episodes?: Episode[] }[]
  imageUrl?: string | null
  coverUrl?: string | null
  authorId?: string
  authorName?: string
  author?: { id: string; name: string }
  artistId?: string
  artistName?: string
  artist?: { id: string; name: string }
  albumType?: string
  trackCount?: number
  fileCount?: number
  tracks?: Track[]
  trackFiles?: FileInfo[]
  ownedAlbumCount?: number
  requestedAlbumCount?: number
  ownedBookCount?: number
  requestedBookCount?: number
  artistType?: string
  country?: string
  albums?: Release[]
  books?: Release[]
  file?: FileInfo | null
  bookFile?: FileInfo | null
  movieFile?: ItemDetail['movieFile']
  backdropUrl?: string | null
  seriesName?: string | null
  seriesPosition?: string | number | null
  publisher?: string
  isbn13?: string
  isbn?: string
  pageCount?: number
  narrator?: string | null
  durationMinutes?: number | null
  audioFiles?: { id: string; path: string; part?: number | null; size?: number }[] | null
  seriesType?: string
  alternateTitles?: string[] | null
  externalId?: string | null
}
function join(...parts: unknown[]) {
  return parts.filter((p) => p !== null && p !== undefined && p !== '').join(' · ')
}
function series(value: Pick<Release, 'seriesName' | 'seriesPosition'>) {
  return value.seriesName
    ? value.seriesName + (value.seriesPosition != null ? ' #' + value.seriesPosition : '')
    : undefined
}
const pad = (n: number) => String(n).padStart(2, '0')
function readerFile(file: Release['file']) {
  return file && readable(file.path) ? file.id : undefined
}
function lengthLabel(ms?: number | null) {
  if (!ms) return
  const seconds = Math.round(ms / 1000)
  return Math.floor(seconds / 60) + ':' + pad(seconds % 60)
}

export function asItem(section: Section, row: RecordData): LibraryItem {
  const item: LibraryItem = {
    id: row.id,
    tmdbId: row.tmdbId,
    seasonCount: row.seasonCount,
    sortName: row.sortName,
    episodeCount: row.episodeCount,
    albumCount: row.albumCount,
    bookCount: row.bookCount,
    file: row.file,
    seriesName: row.seriesName,
    title: row.title || row.name || 'Untitled',
    year: row.year ?? (Number(row.releaseDate?.slice(0, 4)) || null),
    rating: row.rating == null ? null : Number(row.rating),
    genres: Array.isArray(row.genres) ? row.genres.filter((g) => typeof g === 'string') : [],
    runtime: row.runtime ?? row.durationMinutes ?? null,
    kind: row.kind,
    fileAddedAt: row.fileAddedAt ?? row.file?.addedAt ?? null,
    overview: row.overview ?? null,
    posterUrl: row.posterUrl || row.coverUrl || row.imageUrl || null,
    status: row.status ?? null,
    requested: !!row.requested,
    monitored: !!row.monitored,
    hasFile: !!row.hasFile,
    upcoming: !!row.upcoming,
    releaseDate: row.releaseDate ?? null,
    addedAt: row.addedAt ?? '',
  }
  if (section === 'tvshows' || section === 'albums') {
    const tv = section === 'tvshows'
    const total = Number((tv ? row.episodeCount : row.trackCount) ?? 0)
    const owned = Number((tv ? row.downloadedEpisodeCount : row.fileCount) ?? 0)
    item.hasFile = owned > 0
    item.partial = owned > 0 && owned < total
    item.progress = total ? owned + ' / ' + total + (tv ? ' episodes' : ' tracks') : undefined
    if (tv) item.subtitle = row.network ?? undefined
    else if (!item.posterUrl && owned)
      item.posterUrl = '/api/v1/playback/artwork/' + encodeURIComponent(item.id)
  }
  if (section === 'albums' || section === 'books') {
    const album = section === 'albums'
    const id = album ? (row.artistId ?? row.artist?.id) : (row.authorId ?? row.author?.id)
    const name = album ? (row.artistName ?? row.artist?.name) : (row.authorName ?? row.author?.name)
    item.subtitle = join(name, row.narrator && 'Read by ' + row.narrator) || undefined
    if (id && name) item.creator = { id, title: name, section: album ? 'artists' : 'authors' }
  }
  if (section === 'artists' || section === 'authors') {
    const music = section === 'artists'
    const owned = (music ? row.ownedAlbumCount : row.ownedBookCount) ?? 0
    const requested = (music ? row.requestedAlbumCount : row.requestedBookCount) ?? 0
    item.hasFile = owned > 0
    item.progress = join(
      music ? owned + ' album' + (owned === 1 ? '' : 's') : issueLabel(row.kind, owned),
      requested ? requested + ' requested' : item.monitored && !owned ? 'Following' : null
    )
    item.subtitle = music ? join(row.artistType, row.country) : undefined
  }
  return item
}

function playable(
  type: 'episode' | 'movie' | 'stream' | 'book' | 'audiobook',
  id?: string | null,
  duration?: number
) {
  if (!id) return {}
  const file = encodeURIComponent(id)
  const kind = type === 'stream' ? 'tracks' : type === 'audiobook' ? 'books' : type + 's'
  const downloadUrl = '/api/v1/files/' + kind + '/' + file + '/download'
  if (type === 'book') return { downloadUrl }
  return {
    downloadUrl,
    media: {
      src: '/api/v1/playback/' + type + '/' + file,
      kind: type === 'stream' || type === 'audiobook' ? ('audio' as const) : ('video' as const),
      duration,
    },
  }
}

export function asDetail(section: Section, data: RecordData, item?: LibraryItem): ItemDetail {
  const facts: NonNullable<ItemDetail['facts']> = []
  function fact(label: string, value: unknown) {
    if (value != null && value !== '') facts.push({ label, value: String(value) })
  }
  const rows: DetailRow[] = []
  if (section === 'tvshows') {
    fact('Network', data.network)
    fact('Status', enumLabel(data.status))
    for (const season of data.seasons ?? []) {
      for (const ep of season.episodes ?? [])
        rows.push({
          seasonNumber: season.seasonNumber,
          episodeNumber: ep.episodeNumber,
          episodeId: ep.id,
          seasonPoster: season.posterUrl,
          airDate: ep.airDate,
          daysUntil: ep.daysUntil,
          requested: ep.requested,
          title: ep.title || 'Episode ' + ep.episodeNumber,
          group: season.seasonNumber === 0 ? 'Specials' : 'Season ' + season.seasonNumber,
          meta: join(formatDate(ep.airDate?.slice(0, 10)), ep.runtime ? ep.runtime + ' min' : null),
          artwork: ep.stillUrl,
          overview: ep.overview,
          downloading: ep.downloading,
          available: ep.hasFile,
          ...playable('episode', ep.episodeFileId),
        })
    }
  }
  if (section === 'albums') {
    fact('Release', enumLabel(data.albumType))
    const files = new Map(data.trackFiles?.map((f) => [f.id, f]))
    for (const track of data.tracks ?? []) {
      rows.push({
        trackId: track.id,
        title: pad(track.trackNumber) + '  ' + track.title,
        group: 'Disc ' + (track.discNumber || 1),
        meta: join(lengthLabel(track.durationMs), files.get(track.trackFileId ?? '')?.format),
        available: track.hasFile,
        ...playable(
          'stream',
          track.trackFileId,
          track.durationMs ? track.durationMs / 1000 : undefined
        ),
      })
    }
  }
  if (section === 'authors' || section === 'artists') {
    const music = section === 'artists'
    if (music) {
      fact('Type', enumLabel(data.artistType))
      fact('Country', data.country)
    }
    for (const work of (music ? data.albums : data.books) ?? []) {
      rows.push({
        title: work.title,
        artwork: work.imageUrl || work.coverUrl,
        meta: isSeries(work.kind)
          ? formatDate(work.releaseDate?.slice(0, 10))
          : join(
              work.kind === 'audiobook' ? kindNames.audiobook : null,
              work.releaseDate?.slice(0, 4) ?? work.year,
              series(work)
            ),
        requested: work.requested,
        available: work.hasFile ?? (work.fileCount != null ? work.fileCount > 0 : undefined),
        readerFile: work.kind === 'audiobook' ? undefined : readerFile(work.file),
        target: { section: music ? 'albums' : 'books', id: work.id },
      })
    }
  }
  const parts = section === 'books' ? (data.audioFiles ?? []) : []
  const single = parts.length === 1 ? parts[0] : undefined
  if (parts.length > 1)
    for (const [index, part] of parts.entries())
      rows.push({
        title: 'Part ' + (part.part ?? index + 1),
        available: true,
        ...playable('audiobook', part.id),
      })
  if (section === 'books') {
    if (!isSeries(data.kind)) fact('Series', series(data))
    fact('Narrator', data.narrator)
    fact('Publisher', data.publisher)
    fact('Pages', data.pageCount)
    fact('ISBN', data.isbn13 || data.isbn)
  }
  if (section === 'movies') fact('Status', enumLabel(data.status))
  if (section === 'movies' || section === 'tvshows') {
    const date = data.firstAired || data.releaseDate
    if (date) {
      const label = section === 'tvshows' ? 'First aired' : data.upcoming ? 'Releases' : 'Released'
      fact(label, formatDate(date.slice(0, 10)))
    }
  }
  fact(
    'Quality profile',
    typeof data.qualityProfile === 'string' ? data.qualityProfile : data.qualityProfile?.name
  )
  const detail = asItem(section, data)
  const base = item ?? detail
  return {
    ...base,
    ...(section === 'movies'
      ? playable('movie', data.movieFile?.id)
      : section === 'books'
        ? {
            file:
              data.bookFile && parts.length > 1
                ? {
                    ...data.bookFile,
                    size: parts.reduce((sum, part) => sum + Number(part.size ?? 0), 0),
                  }
                : (data.bookFile ?? data.file),
            ...(single
              ? playable(
                  'audiobook',
                  single.id,
                  data.durationMinutes ? data.durationMinutes * 60 : undefined
                )
              : parts.length
                ? {}
                : {
                    ...playable('book', (data.bookFile ?? data.file)?.id),
                    readerFile: readerFile(data.bookFile ?? data.file),
                  }),
          }
        : {}),
    overview: detail.overview ?? base.overview,
    tmdbId: detail.tmdbId ?? base.tmdbId,
    posterUrl: detail.posterUrl ?? base.posterUrl,
    requested: data.requested ?? base.requested,
    monitored: data.monitored ?? base.monitored,
    upcoming: detail.upcoming,
    releaseDate: detail.releaseDate ?? base.releaseDate,
    rating: detail.rating ?? base.rating,
    genres: detail.genres.length ? detail.genres : base.genres,
    creator: detail.creator ?? base.creator,
    backdropUrl: data.backdropUrl ?? null,
    movieFile: data.movieFile ?? null,
    kind: detail.kind ?? base.kind,
    seriesType: data.seriesType,
    alternateTitles: Array.isArray(data.alternateTitles) ? data.alternateTitles : [],
    providerLinked: !!data.externalId,
    facts,
    rows,
  }
}
