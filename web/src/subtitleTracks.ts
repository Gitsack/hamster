/** One track of GET /playback/{movie,episode}/{id}/subtitles */
export type SubtitleTrack = {
  id: string
  source: 'embedded' | 'sidecar' | 'added'
  language: string
  label?: string | null
  forced?: boolean
  hearingImpaired?: boolean
  /** Milliseconds this user moved the track. Positive is later. */
  offset?: number
}
export type SubtitleOptions = {
  preferred: string[]
  languages: string[]
  writable: boolean
  provider: { name: string; url: string } | null
  /** Devices on the local network that share one account cannot add subtitles. */
  sharedDevice: boolean
  canAdd: boolean
  canSetUp: boolean
}
export type SubtitleQuota = {
  remaining?: number | null
  total?: number | null
  resetsAt?: number | null
}
/** This member's own account at the provider. */
export type SubtitleAccount = { username: string | null; quota: SubtitleQuota | null }
export type SubtitleResult = {
  id: string
  language: string
  release: string
  match: 'file' | 'release' | 'source' | 'title'
  hearingImpaired: boolean
  forced: boolean
  /** By a machine, not a person. */
  translated: boolean
  /** Set when this member already added it. */
  track: string | null
}

/** The server spells languages one way. "pt" also accepts "pt-br". */
export function missingLanguages(preferred: string[], found: string[]) {
  return preferred.filter(
    (wanted) => !found.some((code) => code === wanted || code.startsWith(wanted + '-'))
  )
}
/** Forced tracks only cover foreign dialogue, so they do not count. */
export function fullLanguages(tracks: SubtitleTrack[]) {
  return tracks.filter((track) => !track.forced).map((track) => track.language)
}

export function languageName(code: string) {
  if (code === 'und') return 'Unknown language'
  try {
    return new Intl.DisplayNames(['en'], { type: 'language' }).of(code) ?? code
  } catch {
    return code
  }
}
export function missingText(languages: string[]) {
  if (!languages.length) return ''
  return 'No ' + languages.map(languageName).join(' or ') + ' subtitles'
}
export function trackDetails(track: SubtitleTrack) {
  return [
    track.forced && 'Forced',
    track.hearingImpaired && 'Hearing impaired',
    track.source === 'added' ? 'Added' : track.label,
  ]
    .filter(Boolean)
    .join(' · ')
}

export const matchText = {
  file: 'Matches this file',
  release: 'Same release',
  source: 'Same source',
  title: 'Title only',
}

export function quotaText(quota?: SubtitleQuota | null, now = Date.now()) {
  if (quota?.remaining == null) return ''
  const of = quota.total != null ? ' of ' + quota.total : ''
  const one = quota.remaining === 1 && !of
  const text = quota.remaining + of + (one ? ' download' : ' downloads') + ' left today'
  const hours = quota.resetsAt ? Math.ceil((quota.resetsAt * 1000 - now) / 3600000) : 0
  return hours > 0 && hours <= 48 ? text + ', more in ' + hours + ' h' : text
}

const limit = 600000
/** Move by a step, in milliseconds, without leaving what the server accepts. */
export function shifted(offset: number, by: number) {
  return Math.max(-limit, Math.min(limit, offset + by))
}
export function timingText(offset: number) {
  if (!offset) return 'In time'
  return (Math.abs(offset) / 1000).toFixed(1) + ' s ' + (offset > 0 ? 'later' : 'earlier')
}
type Box = { top: number; bottom: number; width: number; height: number }
/** Highest line of the captions, in percent of the video, that keeps them above a menu. */
export function captionLine(video: Box, menu: { top: number }) {
  if (!video.height || menu.top >= video.bottom) return
  // Room for three lines. Browsers draw captions at 5% of the shorter side.
  const text = Math.min(video.width, video.height) * 0.19
  return Math.max(0, ((menu.top - 8 - text - video.top) / video.height) * 100)
}
/** Where a cue belongs, in seconds, or nothing when it is over before the stream starts. */
export function cueTimes(start: number, end: number, by: number) {
  if (end + by <= 0) return
  return { start: Math.max(0, start + by), end: end + by }
}
