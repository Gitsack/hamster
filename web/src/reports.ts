import { isSeries } from './kinds.ts'
import type { Section } from './types'

export const reasons = [
  'wont_play',
  'audio',
  'subtitles',
  'quality',
  'wrong_item',
  'missing',
  'details',
  'other',
] as const
export type Reason = (typeof reasons)[number]

export type Report = {
  id: string
  section: Section
  itemId: string
  partId: string | null
  title: string
  partTitle: string | null
  reason: Reason
  note: string | null
  createdAt: string
  resolvedAt: string | null
  reply: string | null
  kind: string | null
  cover: string | null
  /** False once the title has left the library. */
  inLibrary: boolean
  hasFile: boolean
  /** Only administrators receive these two. */
  reporter?: string
  resolvedBy?: string | null
}

const things: Record<Section, string> = {
  movies: 'movie',
  tvshows: 'episode',
  albums: 'music',
  artists: 'artist',
  books: 'book',
  authors: 'author',
}
const listens = (section: Section, kind?: string | null) =>
  section === 'albums' || kind === 'audiobook'

function missing(section: Section, kind?: string | null) {
  if (section === 'tvshows') return 'Episodes are missing'
  if (section === 'albums') return 'Songs are missing'
  if (section === 'artists') return 'Albums are missing'
  if (section === 'authors')
    return (kind === 'manga' ? 'Volumes' : isSeries(kind ?? '') ? 'Issues' : 'Books') + ' are missing'
  return (kind === 'audiobook' ? 'Parts' : 'Pages') + ' are missing'
}

/** Plain words for a reason, suited to what it is about. */
export function reasonLabel(reason: Reason, section: Section, kind?: string | null): string {
  const reading = section === 'books' && kind !== 'audiobook'
  switch (reason) {
    case 'wont_play':
      return reading ? 'Won’t open' : 'Won’t play'
    case 'audio':
      return 'Wrong or missing audio'
    case 'subtitles':
      return 'Bad or missing subtitles'
    case 'quality':
      return listens(section, kind) ? 'Sounds bad' : reading ? 'Hard to read' : 'Poor picture quality'
    case 'wrong_item':
      return 'Not the right ' + things[section]
    case 'missing':
      return missing(section, kind)
    case 'details':
      return section === 'artists' || section === 'authors'
        ? 'Wrong name or picture'
        : 'Wrong title or cover'
    default:
      return 'Something else'
  }
}

/** What can be wrong with this. Playback problems need a file to have them. */
export function reasonsFor(
  section: Section,
  { kind, hasFile, part }: { kind?: string | null; hasFile: boolean; part?: boolean }
): Reason[] {
  if (section === 'artists' || section === 'authors') return ['missing', 'details', 'other']
  const video = section === 'movies' || section === 'tvshows'
  return reasons.filter((reason) => {
    if (reason === 'details' || reason === 'other') return true
    if (reason === 'missing')
      return section !== 'movies' && !part && (hasFile || section !== 'books')
    if (!hasFile) return false
    if (reason === 'audio') return video
    if (reason === 'subtitles') return video && kind !== 'music_video'
    return true
  })
}

/** The player only knows its file, so its address says what is playing. */
export function playingFile(src: string) {
  const [, kind, id] =
    src.match(/^\/api\/v1\/playback\/(movie|episode|stream|audiobook)\/([0-9a-f-]{36})$/i) ?? []
  if (!id) return
  const section: Section =
    kind === 'movie'
      ? 'movies'
      : kind === 'episode'
        ? 'tvshows'
        : kind === 'stream'
          ? 'albums'
          : 'books'
  return { section, kind: kind === 'audiobook' ? 'audiobook' : undefined, playing: { kind, id } }
}

export type Problem = { key: string; reports: Report[]; related: number }

/**
 * One entry per thing to fix. Reports on the same episode, track or title belong
 * together, and those answered together stay together. `related` counts the other
 * entries about the same title.
 */
export function groupReports(reports: Report[]): Problem[] {
  const groups = new Map<string, Problem>()
  for (const report of reports) {
    const key = [report.itemId, report.partId, report.resolvedAt].join('/')
    const group = groups.get(key)
    if (group) group.reports.push(report)
    else groups.set(key, { key, reports: [report], related: 0 })
  }
  const list = [...groups.values()]
  for (const group of list)
    group.related = list.filter(
      (other) => other !== group && other.reports[0].itemId === group.reports[0].itemId
    ).length
  return list
}

export type Fix = 'releases' | 'metadata' | 'edit' | 'files'

/** Existing tools that suit the reasons, most useful first. */
export function fixesFor(reports: Pick<Report, 'reason' | 'section' | 'kind'>[]): Fix[] {
  const { section, kind } = reports[0]
  const creator = section === 'artists' || section === 'authors'
  const found = new Set<Fix>()
  for (const { reason } of reports) {
    if (reason === 'details') found.add('metadata').add('edit')
    else if (reason === 'quality') found.add('edit')
    else if (reason === 'missing' && (creator || section === 'tvshows')) found.add('metadata')
    if (reason !== 'details') found.add('releases').add('files')
    if (reason === 'other') found.add('metadata').add('edit')
  }
  const possible: Fix[] = [
    // Releases are matched to a title. A person has none, but has a page of titles.
    ...(creator ? [] : (['releases'] as const)),
    // Comics, audiobooks and music videos refresh from their own page.
    ...(!kind || ['movie', 'ebook', 'author'].includes(kind) ? (['metadata'] as const) : []),
    // Albums and books take their settings from the artist or author.
    ...(section === 'albums' || section === 'books' ? [] : (['edit'] as const)),
    ...(creator ? [] : (['files'] as const)),
  ]
  return possible.filter((fix) => found.has(fix))
}
