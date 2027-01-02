import type { Section } from './types'

/** Something to start: files for the player, or a book for the reader or a download. */
export type Playable = {
  kind: 'movie' | 'episode' | 'stream' | 'audiobook' | 'book'
  season?: number
  episode?: number
  /** Set for books. The reader cannot open every format. */
  readable?: boolean
  files: {
    id: string
    title: string
    subtitle?: string | null
    duration?: number | null
    start?: number
    transcode?: boolean
    at?: string
    artist?: string | null
    album?: string | null
  }[]
}
export type NoticeSeason = {
  season: number
  present: number
  total: number | null
  complete: boolean
}
/** GET /me/notices. An answer to this person's own request, never a problem to solve. */
export type Notice = {
  id: string
  /** What to send back when the notice is read. */
  requests: { id: string; askedAt: string; marks: Record<string, number> }[]
  mediaType: 'movie' | 'tv' | 'album' | 'book'
  title: string
  art: string | null
  section: Section | null
  item: string | null
  answer: 'ready' | 'first' | 'complete' | 'declined'
  reason: string | null
  seasons: NoticeSeason[]
  play: Playable | null
}
export type Notices = {
  items: Notice[]
  /** By media type and external ID, for the cards on the Requests page. */
  requests: Record<string, { play: Playable | null; reason: string | null }>
}

const episodes = (n: number) => n + (n === 1 ? ' episode' : ' episodes')

/** "1–3 and 5" */
function ranges(numbers: number[]) {
  const runs: number[][] = []
  for (const n of [...numbers].sort((a, b) => a - b)) {
    const run = runs.at(-1)
    if (run && n === run[1] + 1) run[1] = n
    else runs.push([n, n])
  }
  const parts = runs.flatMap(([a, b]) => 
    b === a ? ['' + a] : b === a + 1 ? ['' + a, '' + b] : [a + '–' + b]
  )
  return parts.length < 2 ? parts.join('') : parts.slice(0, -1).join(', ') + ' and ' + parts.at(-1)
}

function seasonsText(seasons: NoticeSeason[]) {
  const name = (n: number) => (n === 0 ? 'Specials' : 'Season ' + n)
  const complete = seasons.filter((s) => s.complete)
  const started = seasons.filter((s) => !s.complete)
  const parts: string[] = []
  if (complete.length === 1)
    parts.push(
      name(complete[0].season) +
        ' complete' +
        (started.length ? '' : ' · ' + episodes(complete[0].present))
    )
  else if (complete.length)
    parts.push('Seasons ' + ranges(complete.map((s) => s.season)) + ' complete')
  if (started.length === 1) {
    const { season, present, total } = started[0]
    // Only a finished season is called complete, however many episodes are there.
    const count = total && total > present ? present + ' of ' + episodes(total) : episodes(present)
    parts.push(name(season) + ': ' + count + ' ready')
  } else if (started.length) {
    const numbered = started.filter((s) => s.season > 0)
    const names = [
      numbered.length === 1
        ? name(numbered[0].season)
        : numbered.length > 0 && 'Seasons ' + ranges(numbered.map((s) => s.season)),
      started.length > numbered.length && 'Specials',
    ]
    parts.push('Episodes ready in ' + names.filter(Boolean).join(' and '))
  }
  return parts.join(' · ')
}

export function noticeText(notice: Pick<Notice, 'answer' | 'mediaType' | 'seasons' | 'play'>) {
  if (notice.answer === 'declined') return 'Your request was declined'
  if (notice.seasons.length) return seasonsText(notice.seasons)
  if (notice.mediaType === 'movie' || notice.mediaType === 'tv') return 'Ready to watch'
  if (notice.mediaType === 'album' || notice.play?.kind === 'audiobook') return 'Ready to listen'
  return 'Ready to read'
}

/** The button's word, and what a screen reader hears. */
export function playText(play: Playable, title: string) {
  if (play.kind === 'book') return play.readable ? ['Read', 'Read ' + title] : ['Download', 'Download ' + title]
  if (play.kind !== 'episode') return ['Play', 'Play ' + title]
  const code = 'S' + play.season + ' E' + play.episode
  return ['Play ' + code, 'Play ' + title + ' season ' + play.season + ' episode ' + play.episode]
}

/** Changes when there is more to tell about the same title. */
export const noticeKey = (notice: Notice) =>
  notice.id + JSON.stringify(notice.requests.map((r) => [r.askedAt, r.marks]))
