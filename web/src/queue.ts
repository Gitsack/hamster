import type { Section, Target } from './types'

export type Entry = {
  id: string
  title?: string
  status?: string
  downloadClient?: string
  clientType?: string
  progress?: number
  eta?: number
  size?: string
  remaining?: string
  stuck?: boolean
  stalled?: boolean
  idleSeconds?: number
  stallHint?: string
  replacing?: boolean
  recovery?: { outcome: string; message: string }
  /** Set where Hamster retries the title by itself, or would if that were not paused. */
  retries?: { paused: boolean; at?: string; by?: string; running?: string | null }
  severity?: string
  errorMessage?: string
  sourceTitle?: string
  outputPath?: string
  episodeId?: string
  eventType?: string
  coverUrl?: string
  quality?: string
  data?: {
    error?: string
    indexer?: string
    filesImported?: number
    retry?: boolean
    replaces?: string
    reason?: string
    automatic?: boolean
  }
  media?: {
    movieTitle?: string
    albumTitle?: string
    tvShowTitle?: string
    bookTitle?: string
    movieId?: string
    tvShowId?: string
    albumId?: string
    bookId?: string
    seasonNumber?: number
    episodeNumber?: number
    episodeTitle?: string
    episodeId?: string
    artistId?: string
    authorId?: string
  }
  startedAt?: string
  createdAt?: string
  completedAt?: string
  updatedAt?: string
}

export function episodeCode(media: Entry['media']) {
  return media?.seasonNumber != null && media.episodeNumber != null
    ? 'S' +
        String(media.seasonNumber).padStart(2, '0') +
        'E' +
        String(media.episodeNumber).padStart(2, '0')
    : null
}

export function mediaTarget(media: Entry['media']) {
  if (media?.tvShowId) {
    const code = episodeCode(media)
    return {
      href: '#/tvshows/' + media.tvShowId,
      title: [media.tvShowTitle, code, media.episodeTitle].filter(Boolean).join(' · '),
      target: { section: 'tvshows', id: media.tvShowId } as Target,
      query: media.tvShowTitle,
    }
  }
  if (media?.movieId)
    return {
      href: '#/movies/' + media.movieId,
      title: media.movieTitle,
      target: { section: 'movies', id: media.movieId } as Target,
    }
  if (media?.bookId)
    return {
      href: '#/books/' + media.bookId,
      title: media.bookTitle,
      target: { section: 'books', id: media.bookId } as Target,
    }
  if (media?.albumId)
    return {
      href: '#/albums/' + media.albumId,
      title: media.albumTitle,
      target: { section: 'albums', id: media.albumId } as Target,
    }
}

export function transferCover(row: Entry) {
  return (
    row.coverUrl ||
    (row.media?.albumId
      ? '/api/v1/playback/artwork/' + encodeURIComponent(row.media.albumId)
      : undefined)
  )
}

const mediaId = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/i
const scopes = {
  episodeId: 'Episode',
  tvShowId: 'TV show',
  movieId: 'Movie',
  albumId: 'Album',
  bookId: 'Book',
  artistId: 'Artist',
  authorId: 'Author',
}

// Queue rows carry the episode ID at the top level, history nests it in media.
// Prefer it to the show so two episodes never share a recovery timeline.
export function historyScope(query: URLSearchParams) {
  for (const [key, label] of Object.entries(scopes)) {
    const id = query.get(key)
    if (!id || !mediaId.test(id)) continue
    const season = key === 'tvShowId' ? seasonParam(query.get('seasonNumber')) : undefined
    if (season != null)
      return {
        key,
        label: season ? 'Season ' + season : 'Specials',
        param: key + '=' + id + '&seasonNumber=' + season,
      }
    return { key, label, param: key + '=' + id }
  }
}

function seasonParam(value: string | null) {
  return value && /^\d{1,4}$/.test(value) ? Number(value) : undefined
}

export type HistoryPick = { season?: number; episodeId?: string; workId?: string }

// The details sheet narrows a title's history: a season or episode of a show,
// one album of an artist, one book of an author.
export function titleHistoryParam(section: Section, id: string, pick: HistoryPick = {}) {
  if (section === 'tvshows') {
    if (pick.episodeId) return 'episodeId=' + pick.episodeId
    return 'tvShowId=' + id + (pick.season != null ? '&seasonNumber=' + pick.season : '')
  }
  if (section === 'artists') return pick.workId ? 'albumId=' + pick.workId : 'artistId=' + id
  if (section === 'authors') return pick.workId ? 'bookId=' + pick.workId : 'authorId=' + id
  const key = { movies: 'movieId', albums: 'albumId', books: 'bookId' }[section]
  return key + '=' + id
}

export function historyFilter(row: Entry) {
  for (const key of Object.keys(scopes) as (keyof typeof scopes)[]) {
    const id = key === 'episodeId' ? row.episodeId || row.media?.episodeId : row.media?.[key]
    if (id && mediaId.test(id)) return key + '=' + id
  }
  const source = row.title || row.sourceTitle
  return source ? new URLSearchParams({ q: source.slice(0, 120) }).toString() : undefined
}

/** Failed and stalled transfers can be replaced. One whose title has a file needs nothing. */
export function canReplace(row: Entry) {
  return !row.eventType && (row.stalled || (row.status === 'failed' && row.severity !== 'info'))
}

/** Hamster can only pick a replacement for a single movie, episode, album or book. */
export function replaceLabel(row: Entry) {
  const media = row.media
  const linked = media?.movieId || media?.albumId || media?.bookId || row.episodeId
  if (!linked) return 'Block release'
  // 'kept' means an automatic attempt changed nothing yet.
  return row.recovery && row.recovery.outcome !== 'kept' ? 'Look again' : 'Block and try another'
}

/** What a retry pause applies to: one episode, never its show. */
export function retryItem(row: Entry) {
  const media = row.media
  return row.episodeId || media?.movieId || media?.albumId || media?.bookId
}

/** Beside a show's name a pause could be taken for the whole show. This does not promise a
    download, because that depends on the library and on whether the show is followed. */
export const otherEpisodes = 'Other and future episodes are not affected.'

/** Opens Automation at its list of paused titles. */
export const pausedRetriesPath = '#/tools/automation?view=paused'

/** Follows what became of a replacement. The server does not mention pauses in its message. */
export function afterReplacing(outcome: string, paused: boolean) {
  if (!paused) return ''
  return outcome === 'grabbed'
    ? ' Automatic retries stay paused.'
    : ' Hamster will not try again by itself while retries are paused.'
}

/** The job may be stalled, so this must not claim that it makes progress. */
export function untouched(client: string) {
  return 'This does not change its download in ' + client + '.'
}

export type PauseReply = { sending?: boolean; running?: string | null }
/** Says what stopped, and what did not. */
export function pausedMessage(title: string, episode: boolean, reply: PauseReply) {
  return [
    'Automatic retries paused for ' + title + '.',
    reply.sending
      ? 'One release was already being sent and can still arrive.'
      : reply.running && untouched(reply.running),
    episode ? otherEpisodes : 'Other titles continue.',
  ]
    .filter(Boolean)
    .join(' ')
}
export function resumedMessage(title: string) {
  return 'Automatic retries resumed for ' + title + '. The next one can start within minutes.'
}

export function duration(seconds: number) {
  const minutes = Math.max(1, Math.floor(seconds / 60))
  const [n, unit] =
    minutes < 60
      ? [minutes, 'minute']
      : minutes < 1440
        ? [Math.floor(minutes / 60), 'hour']
        : [Math.floor(minutes / 1440), 'day']
  return n + ' ' + unit + (n === 1 ? '' : 's')
}

const commands = ['sabnzbd', 'nzbget', 'transmission', 'qbittorrent', 'deluge']

export function canControl(row: Entry) {
  return (
    !!row.clientType &&
    commands.includes(row.clientType) &&
    (row.status === 'downloading' || row.status === 'queued' || row.status === 'paused')
  )
}

export function batchTargets(visible: Entry[], action: 'pause' | 'resume') {
  const paused = action === 'resume'
  return visible.filter((row) => canControl(row) && (row.status === 'paused') === paused)
}

const byTitle = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })
const title = (row: Entry) => mediaTarget(row.media)?.title || row.title || ''
const eta = (row: Entry) => (row.status !== 'paused' && row.eta && row.eta > 0 ? row.eta : Infinity)

export function filterTransfers(entries: Entry[], term: string, status: string, order: string) {
  const tokens = term.trim().toLowerCase().split(/\s+/)
  const rows = entries.filter((row) => {
    if (status && row.status !== status) return false
    if (!term) return true
    const text = [title(row), row.title, row.downloadClient, row.errorMessage]
      .join(' ')
      .toLowerCase()
    return tokens.every((token) => text.includes(token))
  })
  if (order === 'progress') rows.sort((a, b) => (b.progress ?? 0) - (a.progress ?? 0))
  if (order === 'eta') rows.sort((a, b) => eta(a) - eta(b))
  if (order === 'title') rows.sort((a, b) => byTitle.compare(title(a), title(b)))
  return rows
}

// The Rust worker serializes all queue commands. Stop at the first rejection so
// a busy or unavailable client won't get every remaining request.
export async function runBatch(
  entries: Entry[],
  action: 'pause' | 'resume',
  send: (endpoint: string, index: number) => Promise<void>,
  stopped: () => boolean
) {
  const verb = action === 'pause' ? 'Paused' : 'Resumed'
  let done = 0
  for (const row of entries) {
    if (stopped()) break
    try {
      await send('queue/' + row.id + '/' + action, done)
      done++
    } catch (e) {
      const problem = e instanceof Error ? e.message : 'Client unavailable.'
      const count = verb + ' ' + done + ' of ' + entries.length
      throw new Error(count + '. Stopped at “' + (title(row) || row.id) + '”. ' + problem)
    }
  }
  return verb + ' ' + done + ' of ' + entries.length + ' downloads.'
}
