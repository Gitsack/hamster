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
export const askedLabels: Record<Asked, string> = {
  pending: 'Awaiting approval',
  approved: 'Approved',
  declined: 'Declined',
}

/** The request answers more than Requested or Missing would, but never hides files or a transfer. */
export function statusLabel(entry?: Entry) {
  if (!entry) return
  return entry.request && (entry.status === 'requested' || entry.status === 'missing')
    ? askedLabels[entry.request]
    : labels[entry.status]
}

/** An open request next to what is already on disk, such as a show with missing seasons. */
export function openRequest(entry?: Entry) {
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
