import type { ReactNode } from 'react'
export type Media = { src: string; kind: 'audio' | 'video'; duration?: number }
type Playable = {
  media?: Media
  downloadUrl?: string
  /** File the in-browser reader can open. */
  readerFile?: string
}
export const sections = ['movies', 'tvshows', 'albums', 'artists', 'books', 'authors'] as const
export type Section = (typeof sections)[number]
export type Target = { section: Section; id: string }
export type DetailRow = Playable & {
  episodeId?: string
  trackId?: string
  seasonPoster?: string | null
  airDate?: string | null
  title: string
  meta?: string
  artwork?: string | null
  overview?: string | null
  downloading?: boolean
  seasonNumber?: number
  episodeNumber?: number
  requested?: boolean
  group?: string
  available?: boolean
  target?: Target
}
export type User = {
  id: string
  email: string
  fullName: string | null
  isAdmin: boolean
  localAccess?: boolean
  /** Names this sign-in. Requests carry it, so they never act for whoever signs in next. */
  session?: string
}
export type LibraryItem = {
  tmdbId?: number | string | null
  seasonCount?: number
  sortName?: string
  episodeCount?: number
  albumCount?: number
  bookCount?: number
  file?: { id: string; path: string; size: string | number; format?: string | null } | null
  seriesName?: string | null
  subtitle?: string
  progress?: string
  kind?: string
  partial?: boolean
  creator?: Target & { title: string }
  id: string
  title: string
  year: number | null
  rating: number | null
  genres: string[]
  runtime: number | null
  fileAddedAt: string | null
  overview: string | null
  posterUrl: string | null
  status: string | null
  requested: boolean
  monitored: boolean
  hasFile: boolean
  /** A film without a file that is known to be unreleased. The server decides. */
  upcoming?: boolean
  releaseDate?: string | null
  addedAt: string
}
export type ItemDetail = LibraryItem &
  Playable & {
    rows?: DetailRow[]
    facts?: { label: string; value: string }[]
    backdropUrl: string | null
    seriesType?: string
    alternateTitles?: string[]
    providerLinked?: boolean
    movieFile: {
      id?: string
      path: string
      size: number | string
      quality: unknown
      summary: string | null
    } | null
  }
export type ScanPreview = {
  files: {
    path: string
    title: string
    year: number | null
    tmdb: { id: number; title: string } | null
  }[]
  truncated: boolean
  skipped: number
  lookups: number
  failures: number
}
export type Props = {
  api?: import('./api').Api
  enabled?: Section[]
  writable?: boolean
  checkSession?: () => Promise<void>
  context?: import('./Tools').Context
  page?: import('./navigation').Route
  actions?: (item: ItemDetail, section: Section) => ReactNode
  section: Section
  selectedId?: string
  navigate: (section: Section, id?: string) => void
  user: User | null
  movies?: LibraryItem[]
  error: Error | null
  /** The library list is being fetched, for the first time or again. */
  loading: boolean
  login: (email: string, password: string) => Promise<void>
  logout: () => Promise<void>
  refresh: () => void
  detail: (id: string) => Promise<ItemDetail>
  roots: () => Promise<{ id: string; name: string }[]>
  scan: (id: string, lookup: boolean) => Promise<ScanPreview>
}
/** GET /{movies,tvshows,artists,authors}/{id}/settings */
export type TitleSettings = {
  qualityProfileId: string | null
  rootFolderId: string | null
  rootFolderPath: string | null
  monitored: boolean
  mediaType: string
  files: number
  bytes: number
  /** Present with ?rootFolderId= for a different folder. */
  move?: {
    rootFolderId: string
    from: string | null
    to: string
    files?: number
    bytes?: number
    missing?: number
    conflicts?: string[]
    /** The folders are on different disks, so the files are copied first. */
    copy?: boolean
    /** Free bytes in the new folder. */
    free?: number
    /** Offline folder, missing space or another reason moving is refused. */
    unavailable?: string
  }
}
