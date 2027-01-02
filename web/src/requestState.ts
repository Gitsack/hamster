import type { Section } from './types'

export type Status = 'available' | 'partial' | 'requested' | 'downloading' | 'missing'
/** A member's own request, in the words the Requests page uses. */
export type Asked = 'pending' | 'approved' | 'declined'
export type Entry = {
  status: Status
  libraryId: string | null
  downloadId: string | null
  files: number
  total: number
  /** Only sent to members. Null when they have not asked for the title. */
  request?: Asked | null
  /** A film in the library that is not released yet, and when it is due. */
  upcoming?: { releaseDate: string | null; year: number | null }
}

/** What approvals cover. Artists and authors arrive with an album or book. */
export const requestSections = ['movies', 'tvshows', 'albums', 'books'] as const
export type RequestSection = (typeof requestSections)[number]
export const mediaTypes = { movies: 'movie', tvshows: 'tv', albums: 'album', books: 'book' } as const

export function isRequestSection(section: string): section is RequestSection {
  return (requestSections as readonly string[]).includes(section)
}

const labels: Record<Status, string> = {
  available: 'In library',
  partial: 'Partially available',
  requested: 'Requested',
  downloading: 'Downloading',
  missing: 'Missing',
}
/** Everything the badges show, for names read aloud. */
export function statusText(entry?: Entry) {
  const asked = openRequest(entry)
  const text = [statusLabel(entry), isUpcoming(entry) && asked && requestLabel(asked)]
  return text.filter(Boolean).join(' · ') || undefined
}
export function requestLabel(asked: Asked | 'requested') {
  return asked === 'requested' ? labels.requested : askedLabels[asked]
}
export const askedLabels: Record<Asked, string> = {
  pending: 'Awaiting approval',
  approved: 'Approved',
  declined: 'Declined',
}

/** Files and transfers say more than a release date. */
export function isUpcoming(entry?: Entry) {
  return !!entry?.upcoming && (entry.status === 'requested' || entry.status === 'missing')
}

/** The request answers more than Requested or Missing would, but never hides files or a transfer. */
export function statusLabel(entry?: Entry) {
  if (!entry) return
  if (isUpcoming(entry)) return 'Upcoming'
  return entry.request && (entry.status === 'requested' || entry.status === 'missing')
    ? askedLabels[entry.request]
    : labels[entry.status]
}

/**
 * The request next to another state: a show with missing seasons, or a film that is not
 * out yet. For a film this also says that the library wants it, whoever asked.
 */
export function openRequest(entry?: Entry): Asked | 'requested' | undefined {
  if (isUpcoming(entry))
    return entry?.request ?? (entry?.status === 'requested' ? 'requested' : undefined)
  return entry?.status === 'partial' && entry.request ? entry.request : undefined
}

/**
 * Whether asking would change anything: the title is unknown, has no files and nobody
 * approved it yet, or is a show with missing episodes. One request per member and title.
 */
export function canRequest(section: Section, entry?: Entry) {
  if (!isRequestSection(section)) return false
  if (!entry) return true
  if (entry.request) return false
  return entry.status === 'missing' || (section === 'tvshows' && entry.status === 'partial')
}
