export type User = { id: string; email: string; fullName: string | null; isAdmin: boolean }
export type Movie = {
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
  addedAt: string
}
export type MovieDetail = Movie & {
  backdropUrl: string | null
  movieFile: {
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
  user: User | null
  movies?: Movie[]
  error?: string
  login: (email: string, password: string) => Promise<void>
  logout: () => Promise<void>
  refresh: () => void
  detail: (id: string) => Promise<MovieDetail>
  roots: () => Promise<{ id: string; name: string }[]>
  scan: (id: string, lookup: boolean) => Promise<ScanPreview>
}
