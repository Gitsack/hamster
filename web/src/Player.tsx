import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { Api } from './api'
import type { Context } from './Tools'
import { CatalogCover } from './CatalogCover'
import { DetailStrip } from './DetailStrip'
import Subtitles from './Subtitles'
import { browserProbe, decodable } from './playable'
import { ApiError } from './apiError'
import { isRemoteArtwork } from './artwork'
import { chapterAt, chapterEnded, nextChapter, previousChapter } from './chapters'
import { clock } from './clock'
import { continueRow, minutes, type NextEpisode, type RowEntry } from './continuePlaying'
import { parsePlace } from './epub'
import { episodeCode } from './SeriesGuide'
import { ChapterMarks, PlayerChapters, useChapters } from './PlayerChapters'
import { isEpisode, PlayerUpNext, useAutoplay, useFollowing } from './PlayerUpNext'
import { useMediaSession } from './mediaSession'
import { pickerOpen, usePlayerKeys } from './playerKeys'
import { PlayerFullscreen, useFullscreen } from './PlayerFullscreen'
import { ReportPlaying } from './ReportProblem'
import { PlayerQuality } from './PlayerQuality'
import { PlayerSleep, type Sleep } from './PlayerSleep'
import { PlayerSpeed, useSpeed } from './PlayerSpeed'
import {
  createContext,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from 'react'
import {
  BookOpen,
  ChevronDown,
  ChevronUp,
  Download,
  ListMusic,
  ListPlus,
  ListVideo,
  Pause,
  Play,
  RotateCcw,
  RotateCw,
  SkipBack,
  SkipForward,
  Volume2,
  VolumeX,
  X,
} from 'lucide-react'
import type { DetailRow, ItemDetail, Media } from './types'
import './player.css'
import { usePlayerHeight } from './usePlayerHeight'

// artist, album and art describe the track to the system's own media controls.
type Track = Media & {
  title: string
  subtitle: string
  artist?: string
  album?: string
  art?: string
}
type Queue = { tracks: Track[]; index: number; resume?: Bookmark }
// place is set for EPUBs, whose start is a percentage instead of a page.
type Bookmark = {
  src: string
  start: number
  transcode: boolean
  updated: number
  place?: string
  /** The server has had this place in an EPUB. Once it no longer does, it was removed elsewhere. */
  synced?: boolean
}
const retention = 30 * 24 * 60 * 60 * 1000
const validPath = (src: string) =>
  /^\/api\/v1\/playback\/(stream|movie|episode|audiobook|book)\/[a-zA-Z0-9_-]+$/.test(src)
/** Artwork that is safe to keep: a known provider or our own cover, without a query. */
const savedArt = (art: unknown) =>
  typeof art === 'string' &&
  !/[?#]/.test(art) &&
  (isRemoteArtwork(art) || /^\/api\/v1\/playback\/artwork\/[a-zA-Z0-9_/-]+$/.test(art))
    ? art
    : undefined
const savedText = (text: unknown) => (typeof text === 'string' ? text.slice(0, 200) : undefined)

// Only local file identifiers and playback metadata are saved. Never persist a
// credential, query string or arbitrary URL received from another page.
function historyFor(
  userId: string,
  publish: (
    src: string,
    start: number,
    transcode: boolean,
    duration?: number,
    place?: string,
    turned?: number
  ) => void
) {
  const key = 'hamster.playback.v1.' + userId
  let recent: Bookmark[] = []
  let saved: Queue | undefined
  // Changed by hand and not played since. An open player must not undo that.
  const held = new Set<string>()
  const fresh = (updated: number) => Number.isFinite(updated) && Date.now() - updated < retention
  try {
    const raw = JSON.parse(localStorage.getItem(key) || 'null')
    if (Array.isArray(raw?.recent)) {
      recent = raw.recent
        .filter(
          (b: Bookmark) =>
            b &&
            typeof b.src === 'string' &&
            validPath(b.src) &&
            fresh(b.updated) &&
            Number.isFinite(b.start) &&
            b.start > 0 &&
            typeof b.transcode === 'boolean' &&
            (b.place === undefined || !!parsePlace(b.place))
        )
        .slice(0, 50)
    }
    const queue: Queue | undefined = raw?.queue
    if (
      queue &&
      fresh(raw.updated) &&
      Array.isArray(queue.tracks) &&
      queue.tracks.length <= 100 &&
      Number.isInteger(queue.index) &&
      queue.tracks[queue.index] &&
      queue.tracks.every(
        (t) =>
          t &&
          typeof t.src === 'string' &&
          validPath(t.src) &&
          ['audio', 'video'].includes(t.kind) &&
          typeof t.title === 'string' &&
          typeof t.subtitle === 'string' &&
          (t.duration === undefined || (Number.isFinite(t.duration) && t.duration >= 0))
      )
    )
      saved = {
        tracks: queue.tracks.map((t) => ({
          ...t,
          artist: savedText(t.artist),
          album: savedText(t.album),
          art: savedArt(t.art),
        })),
        index: queue.index,
      }
  } catch {
    /* Storage may be disabled or corrupt. Playback still works. */
  }
  function save() {
    try {
      if (!saved && !recent.length) localStorage.removeItem(key)
      else localStorage.setItem(key, JSON.stringify({ updated: Date.now(), recent, queue: saved }))
    } catch {
      /* Private browsing and quota limits should not block playback. */
    }
  }
  function remember(queue?: Queue) {
    saved = undefined
    if (queue) {
      // Preserve the current item, then upcoming items, even in a long series.
      const offset = Math.min(queue.index, Math.max(0, queue.tracks.length - 100))
      const tracks = queue.tracks.slice(offset, offset + 100).map((t) => ({
        title: t.title.slice(0, 200),
        subtitle: t.subtitle.slice(0, 200),
        artist: savedText(t.artist),
        album: savedText(t.album),
        art: savedArt(t.art),
        src: t.src,
        kind: t.kind,
        duration: t.duration,
      }))
      if (tracks.every((t) => validPath(t.src))) saved = { tracks, index: queue.index - offset }
    }
    save()
  }
  return {
    saved,
    remember,
    find: (src: string) => recent.find((b) => b.src === src),
    clear() {
      recent = []
      remember()
    },
    remove(src: string) {
      held.add(src)
      recent = recent.filter((b) => b.src !== src)
      save()
    },
    /** The server never drops a place in an EPUB by itself, so follow what it says. */
    reconcile(positions: Position[]) {
      const before = JSON.stringify(recent)
      recent = recent.flatMap((b) => {
        if (!b.place) return b
        const position = positions.find((p) => playbackPath(p) === b.src)
        if (!position) return b.synced ? [] : b
        const synced = position.place === b.place || Date.parse(position.at) >= b.updated
        return synced ? { ...b, synced } : b
      })
      if (JSON.stringify(recent) !== before) save()
    },
    /** The server refused this place, because it was cleared after the reader got there. */
    drop(src: string, place?: string) {
      recent = recent.filter((b) => b.src !== src || b.place !== place)
      save()
    },
    played(src: string) {
      held.delete(src)
    },
    mark(
      src: string,
      start: number,
      transcode: boolean,
      total = 0,
      ended = false,
      place?: string,
      turned?: number
    ) {
      if (!validPath(src) || !Number.isFinite(start) || (!ended && start < 1)) return
      if (held.has(src)) return
      // The server applies the same rule to mark a movie or episode as watched.
      const watched = /\/(movie|episode)\//.test(src) && total > 0 && start >= total * 0.9
      const finished = ended || watched
      recent = recent.filter((b) => b.src !== src)
      if (!finished) recent.unshift({ src, start, transcode, updated: Date.now(), place })
      recent = recent.slice(0, 50)
      // A file that breaks off early is over, but it was not watched.
      publish(src, finished && !watched ? 0 : start, transcode, total || undefined, place, turned)
      // Finishing a book must not drop a queue of music.
      if (finished && saved?.tracks.at(-1)?.src === src && saved.index === saved.tracks.length - 1)
        saved = undefined
      save()
    },
  }
}
type Journal = ReturnType<typeof historyFor>

/** Drops saved positions on this device after a title is marked by hand. */
export function usePlaybackHistory() {
  const { journal } = useContext(Commands)!
  return (sources: (string | undefined)[]) => {
    for (const src of sources) if (src) journal.remove(src)
  }
}

const Commands = createContext<{
  journal: Journal
  findPosition: (src: string) => Bookmark | undefined
  /** False while the server's positions are still on their way. */
  positionsReady: boolean
  /** Drops the position on this device and shows that everywhere. */
  forget: (src: string) => void
  play: (queue: Queue) => void
  append?: (track: Track) => void
} | null>(null)

// Keep the active media element mounted while the collection and detail routes change.
export function Playback({
  children,
  userId,
  sync,
  checkSession,
  closeDetails,
}: {
  children: ReactNode
  userId: string
  sync?: Api
  checkSession?: () => Promise<void>
  closeDetails?: () => void
}) {
  const cache = useQueryClient()
  const send = useRef(sync)
  send.current = sync
  const [, redraw] = useState(0)
  const [journal] = useState(() => {
    // Coalesce slow writes, retaining the final position after pause or completion.
    const pending = new Map<
      string,
      { start: number; transcode: boolean; duration?: number; place?: string; turned?: number }
    >()
    // Clearings of a place in an EPUB on any device, as this one heard of them. A page turned
    // before that must not bring the place back, however late its save arrives.
    const clearings = new Map<string, { id: string; at: number }>()
    let writing = false
    async function flush() {
      writing = true
      while (pending.size) {
        const [src, { turned, ...mark }] = pending.entries().next().value!
        pending.delete(src)
        // The server forgets clearings after as long, so it could no longer tell. The place stays
        // on this device.
        if (turned && Date.now() - turned >= retention) continue
        const clearing = clearings.get(src)
        if (turned && clearing && turned <= clearing.at) {
          journal.drop(src, mark.place)
          redraw((n) => n + 1)
          continue
        }
        const known = turned ? { known: clearing?.id ?? '' } : {}
        const [, , , , kind, id] = src.split('/')
        try {
          if (send.current) {
            await send.current('user/resume', { userId, kind, id, ...mark, ...known }, undefined, 'PUT')
            const watched = !!mark.duration && mark.start >= mark.duration * 0.9
            // Only a finished episode changes what comes next.
            void cache.invalidateQueries({ queryKey: ['resume', userId], exact: !watched })
            if (watched)
              void cache.invalidateQueries({ queryKey: ['watched', userId] })
          }
        } catch (error) {
          /* Local history works when the server is unreachable. */
          if (!turned || !(error instanceof ApiError) || error.status !== 409) continue
          const { cleared, age } = error.body as { cleared: string; age: number }
          clearings.set(src, { id: cleared, at: Date.now() - age })
          // Judge it again, unless the reader has moved on.
          if (!pending.has(src)) pending.set(src, { turned, ...mark })
        }
      }
      writing = false
    }
    const journal = historyFor(userId, (src, start, transcode, duration, place, turned) => {
      if (!send.current || !/\/[0-9a-f-]{36}$/i.test(src)) return
      pending.set(src, { start, transcode, duration, place, turned })
      if (!writing) void flush()
    })
    return journal
  })
  const [restore, setRestore] = useState(journal.saved)
  const { data: positions, isError: unknownPositions } = useQuery({
    queryKey: ['resume', userId],
    enabled: !!sync && !!(closeDetails || restore),
    queryFn: ({ signal }) => sync!<Position[]>('user/resume', undefined, signal),
  })
  function findPosition(src: string) {
    const local = journal.find(src)
    const position = positions?.find((p) => src === playbackPath(p))
    if (positions && !position && local?.synced) return
    return position ? newer(src, position, local) : local
  }
  useEffect(() => {
    if (positions) journal.reconcile(positions)
  }, [positions, journal])
  function forget(src: string) {
    journal.remove(src)
    redraw((n) => n + 1)
  }
  const [queue, setQueue] = useState<Queue>()
  const [minimized, setMinimized] = useState(false)
  const [revision, setRevision] = useState(0)
  // Survives track changes and a newly started queue. Closing the player ends it.
  const [sleep, setSleep] = useState<Sleep>()
  useEffect(() => {
    if (queue) journal.remember(queue)
  }, [queue, journal])
  function play(next: Queue) {
    setRestore(undefined)
    setMinimized(false)
    setQueue(next)
    setRevision((n) => n + 1)
    closeDetails?.()
  }
  function dismiss() {
    setRestore(undefined)
    setQueue(undefined)
    setSleep(undefined)
    journal.remember()
  }
  function append(track: Track) {
    setQueue((q) => q && { ...q, tracks: [...q.tracks, track] })
  }
  /** Continue an episode with the one after it, unless something else is queued. */
  function follow(track: Track) {
    setQueue((q) =>
      q && q.index === q.tracks.length - 1 ? { ...q, tracks: [...q.tracks, track] } : q
    )
  }
  return (
    <Commands.Provider
      value={{
        play,
        journal,
        findPosition,
        forget,
        positionsReady: !sync || !!positions || unknownPositions,
        append: queue ? append : undefined,
      }}
    >
      <div inert={!minimized && queue?.tracks[queue.index]?.kind === 'video'}>{children}</div>
      {restore && (
        <Restore
          queue={restore}
          journal={journal}
          dismiss={dismiss}
          resume={(resume) => {
            setRestore(undefined)
            setQueue({ ...restore, resume })
          }}
        />
      )}
      {queue && (
        <Player
          key={revision}
          journal={journal}
          checkSession={checkSession}
          queue={queue}
          minimized={minimized}
          setMinimized={setMinimized}
          close={dismiss}
          report={sync}
          sleep={sleep}
          setSleep={setSleep}
          follow={follow}
          select={(index) => setQueue((q) => q && { ...q, index, resume: undefined })}
        />
      )}
    </Commands.Provider>
  )
}

function Restore({
  queue,
  journal,
  dismiss,
  resume,
}: {
  queue: Queue
  journal: Journal
  dismiss: () => void
  resume: (mark?: Bookmark) => void
}) {
  const current = queue.tracks[queue.index]
  const mark = useContext(Commands)!.findPosition(current.src)
  const container = useRef<HTMLElement>(null)
  usePlayerHeight(container)
  return (
    <aside ref={container} className="player resume" aria-label="Saved play queue">
      <strong>{current.title}</strong>
      <button className="primary" onClick={() => resume(mark)}>
        <Play />
        Resume {mark && clock(mark.start)}
      </button>
      <button
        title="Clear this account’s playback history on this device"
        onClick={() => {
          journal.clear()
          dismiss()
        }}
      >
        Clear local history
      </button>
      <button className="icon" aria-label="Dismiss queue" title="Dismiss queue" onClick={dismiss}>
        <X />
      </button>
    </aside>
  )
}

function trackFor(item: ItemDetail, row?: DetailRow): Track | undefined {
  const source = row ?? item
  if (!source.media) return
  const subtitle = row
    ? [item.title, row.group].filter(Boolean).join(' · ')
    : item.subtitle || String(item.year ?? '')
  const video = source.media.kind === 'video'
  return {
    ...source.media,
    title: source.title,
    subtitle,
    artist: row && video ? item.title : (item.creator?.title ?? item.subtitle),
    album: row && (video ? row.group : item.title),
    art: item.posterUrl ?? undefined,
  }
}

export function MediaActions({ item, row }: { item: ItemDetail; row?: DetailRow }) {
  const commands = useContext(Commands)!
  const [added, setAdded] = useState(false)
  const track = trackFor(item, row)
  const download = row ? row.downloadUrl : !track && item.downloadUrl
  const playAll = !row && !track && item.rows?.some((r) => r.media)
  if (!track && !download && !playAll && !item.readerFile) return null
  const bookmark = track && commands.findPosition(track.src)
  function play(resume?: Bookmark) {
    if (!row && track) return commands.play({ tracks: [track], index: 0, resume })
    const playable = item.rows?.filter((r) => r.media) ?? []
    const tracks = playable.map((r) => trackFor(item, r)!)
    if (tracks.length) commands.play({ tracks, resume, index: row ? playable.indexOf(row) : 0 })
  }
  const title = (row ?? item).title
  const restart = !row && !!bookmark
  const label = playAll ? 'Play all' : restart ? 'Play from beginning' : 'Play'
  return (
    <div className={row ? 'row-buttons' : 'media-buttons'}>
      {!row && item.readerFile && (
        <ReadButton book={item.id} file={item.readerFile} title={title} />
      )}
      {(track || playAll) && (
        <button
          className={row || restart ? 'icon' : 'primary'}
          onClick={() => play()}
          aria-label={label + ' ' + title}
          title={label}
        >
          {restart ? <RotateCcw /> : <Play />}
          {!row && !restart && <span>{label}</span>}
        </button>
      )}
      {bookmark && (
        <button
          className={row ? 'icon' : 'primary'}
          title={'Resume at ' + clock(bookmark.start)}
          aria-label={'Resume ' + title + ' at ' + clock(bookmark.start)}
          onClick={() => play(bookmark)}
        >
          {row ? <RotateCw /> : <Play />}
          {!row && (
            <span>
              Resume<span className="resume-time"> {clock(bookmark.start)}</span>
            </span>
          )}
        </button>
      )}
      {track && commands.append && (
        <button
          className="icon"
          aria-label={'Add to queue ' + title}
          title={added ? 'Added to queue' : 'Add to queue'}
          onClick={() => {
            commands.append?.(track)
            setAdded(true)
          }}
        >
          {added ? <ListMusic /> : <ListPlus />}
          {added && (
            <span className="sr" role="status">
              {title} added to queue
            </span>
          )}
        </button>
      )}
      {download && (
        <a
          className="download"
          href={download}
          download
          title="Download original"
          aria-label={'Download ' + title}
        >
          <Download />
          {!row && <span>Download</span>}
        </a>
      )}
    </div>
  )
}

// Queue every playable track of several titles, such as an artist's albums, in order.
export function PlayCollection({
  title,
  load,
}: {
  title: string
  load: () => Promise<ItemDetail[]>
}) {
  const commands = useContext(Commands)!
  const [state, setState] = useState<'idle' | 'loading' | 'empty' | 'failed'>('idle')
  async function play() {
    setState('loading')
    try {
      const tracks = (await load()).flatMap((item) =>
        (item.rows ?? []).filter((row) => row.media).map((row) => trackFor(item, row)!)
      )
      if (!tracks.length) return setState('empty')
      setState('idle')
      commands.play({ tracks, index: 0 })
    } catch {
      setState('failed')
    }
  }
  return (
    <div className="media-buttons">
      <button
        className="primary"
        onClick={play}
        disabled={state === 'loading'}
        aria-label={'Play all ' + title}
        title="Play all"
      >
        <Play />
        <span>{state === 'loading' ? 'Loading…' : 'Play all'}</span>
      </button>
      {(state === 'empty' || state === 'failed') && (
        <span role="alert">
          {state === 'empty' ? 'Nothing here can be played yet.' : 'Could not load the tracks.'}
        </span>
      )}
    </div>
  )
}

const readerPath = (file: string) => '/api/v1/playback/book/' + encodeURIComponent(file)
/** The reader has an address of its own, so Back closes it and a link opens it. */
export const readerRoute = (book: string) => '#/books/' + encodeURIComponent(book) + '?read'

export function ReadButton({
  book,
  file,
  title,
  row,
}: {
  book: string
  file: string
  title: string
  row?: boolean
}) {
  const mark = useContext(Commands)!.findPosition(readerPath(file))
  const page = mark && bookPlace(mark)
  const label = page ? 'Continue' : 'Read'
  return (
    <button
      className={row ? 'icon' : 'primary'}
      aria-label={label + ' ' + title + (page ? ' at ' + page : '')}
      title={page ? 'Continue at ' + page : 'Read'}
      onClick={() => (location.hash = readerRoute(book))}
    >
      <BookOpen />
      {!row && (
        <span>
          {label}
          {page && <span className="resume-time"> {page}</span>}
        </span>
      )}
    </button>
  )
}

/** Starts an EPUB over. The only way to drop its place once it has left Continue playing. */
export function ClearPlace({
  context: { request, user },
  file,
  title,
  cleared,
}: {
  context: Context
  file: string
  title: string
  cleared: () => void
}) {
  const { findPosition, forget } = useContext(Commands)!
  const cache = useQueryClient()
  const busy = useRef(false)
  const [error, setError] = useState(false)
  const src = readerPath(file)
  const mark = findPosition(src)
  if (!mark?.place) return null
  async function clear() {
    if (
      busy.current ||
      !window.confirm(
        `Clear your reading position in “${title}”? You are at ${bookPlace(mark!)}. ` +
          'It will open from the beginning on all your devices. The book stays in the library.'
      )
    )
      return
    busy.current = true
    setError(false)
    try {
      await request(
        'user/resume',
        { userId: user.id, kind: 'book', id: file, start: 0, transcode: false },
        undefined,
        'PUT'
      )
      // Moves the focus before this button goes.
      cleared()
      forget(src)
      await cache.invalidateQueries({ queryKey: ['resume', user.id] })
    } catch {
      setError(true)
    } finally {
      busy.current = false
    }
  }
  return (
    <>
      <button onClick={() => void clear()}>
        <RotateCcw />
        Clear reading position
      </button>
      {error && <p role="alert">Couldn’t clear the reading position. Try again.</p>}
    </>
  )
}

/** The page of a comic or PDF, or how much of an EPUB has been read. */
const bookPlace = (mark: Pick<Bookmark, 'start' | 'place'>) =>
  mark.place ? Math.round(mark.start) + '%' : 'page ' + mark.start

/** Where the user stopped in a book, kept with the playback positions. */
export function useBookmark(file: string) {
  const { journal, findPosition, positionsReady } = useContext(Commands)!
  const src = readerPath(file)
  const mark = findPosition(src)
  // Another device may have read on since this one last asked. Offline, open anyway.
  const cache = useQueryClient()
  const [asked, setAsked] = useState(false)
  useEffect(() => {
    const done = () => setAsked(true)
    const limit = setTimeout(done, 3000)
    void cache.invalidateQueries({ queryKey: ['resume'] }).then(done, done)
    return () => clearTimeout(limit)
  }, [cache])
  return {
    ready: positionsReady && asked,
    page: mark?.place ? undefined : mark?.start,
    place: mark?.place,
    /** The same for an EPUB, whose pages depend on the screen and the text size. */
    savePlace: (percent: number, place: string, ended: boolean, turned: number) => {
      journal.played(src)
      journal.mark(src, percent, false, 100, ended, place, turned)
    },
    // The first and the last page leave nothing to continue.
    save: (page: number, total: number) => {
      // Reading on after removing the bookmark by hand sets it again.
      journal.played(src)
      journal.mark(src, page, false, 0, page <= 1 || page >= total)
    },
  }
}

type Session = {
  journal: Journal
  checkSession?: () => Promise<void>
  queue: Queue
  close: () => void
  select: (index: number) => void
  follow: (track: Track) => void
  sleep?: Sleep
  setSleep: (sleep?: Sleep) => void
}
function Player(
  props: Session & {
    minimized: boolean
    setMinimized: (value: boolean) => void
    /** Set when problems can be reported. */
    report?: Api
  }
) {
  const { queue, select, close, minimized, setMinimized, report } = props
  const container = useRef<HTMLElement>(null)
  usePlayerHeight(container)
  const [volume, setVolume] = useState(1)
  const [muted, setMuted] = useState(false)
  const track = queue.tracks[queue.index]
  const video = track.kind === 'video'
  const expanded = video && !minimized
  const fullscreen = useFullscreen(container, expanded)
  function toggleMute() {
    if (!volume) setVolume(1)
    setMuted(!(muted || !volume))
  }
  function toggleFullscreen() {
    setMinimized(false)
    fullscreen.toggle()
  }
  usePlayerKeys(container, expanded, {
    m: toggleMute,
    ...(video && { f: toggleFullscreen }),
  })
  useEffect(() => {
    if (!video || minimized) return
    const handleKey = (event: KeyboardEvent) => {
      // Escape first closes an open menu or leaves full screen.
      const menu = event.target instanceof Element && event.target.closest('select')
      if (event.key !== 'Escape' || document.fullscreenElement || (menu && pickerOpen(menu))) return
      setMinimized(true)
    }
    const frame = requestAnimationFrame(() => container.current?.focus())
    window.addEventListener('keydown', handleKey)
    return () => {
      window.removeEventListener('keydown', handleKey)
      cancelAnimationFrame(frame)
    }
  }, [video, minimized, setMinimized])
  return (
    <aside
      ref={container}
      tabIndex={-1}
      aria-label="Media player"
      className={'player ' + (expanded ? 'expanded' : '')}
      data-idle={fullscreen.idle}
    >
      <Transport
        key={queue.index}
        track={track}
        muted={muted}
        volume={volume}
        container={container}
        expanded={expanded}
        {...props}
      >
        <div className="player-options">
          {queue.tracks.length > 1 && (
            <label className="queue-select" title="Play queue">
              <ListMusic />
              {queue.index + 1}/{queue.tracks.length}
              <select
                aria-label="Play queue"
                value={queue.index}
                onChange={(event) => select(Number(event.target.value))}
              >
                {queue.tracks.map((t, i) => (
                  <option key={i} value={i}>
                    {i + 1}. {t.title} · {t.subtitle}
                  </option>
                ))}
              </select>
            </label>
          )}
          <button
            className="icon"
            aria-label={muted || !volume ? 'Unmute' : 'Mute'}
            title={(muted || !volume ? 'Unmute' : 'Mute') + ' (m)'}
            onClick={toggleMute}
          >
            {muted || !volume ? <VolumeX /> : <Volume2 />}
          </button>
          <input
            type="range"
            className="volume"
            aria-label="Volume"
            min="0"
            max="1"
            step="0.05"
            value={muted ? 0 : volume}
            onChange={(event) => {
              setVolume(Number(event.target.value))
              setMuted(false)
            }}
          />
          {report && <ReportPlaying request={report} src={track.src} title={track.title} />}
          {expanded && <PlayerFullscreen active={fullscreen.active} toggle={toggleFullscreen} />}
          {video && (
            <button
              className="icon"
              aria-label={minimized ? 'Expand video' : 'Minimize video'}
              title={minimized ? 'Expand video' : 'Minimize video'}
              onClick={() => setMinimized(!minimized)}
            >
              {minimized ? <ChevronUp /> : <ChevronDown />}
            </button>
          )}
          <button className="icon" aria-label="Close player" title="Close player" onClick={close}>
            <X />
          </button>
        </div>
      </Transport>
    </aside>
  )
}

// auto: Hamster chose transcoding because this browser cannot decode the file.
type Source = { transcode: boolean; start: number; hls?: boolean; auto?: boolean }
function Transport({
  queue,
  journal,
  checkSession,
  track,
  select,
  follow,
  children,
  muted,
  volume,
  sleep,
  setSleep,
  container,
  expanded,
}: Session & {
  track: Track
  children: ReactNode
  muted: boolean
  volume: number
  container: RefObject<HTMLElement | null>
  expanded: boolean
}) {
  const [source, setSource] = useState<Source>(queue.resume ?? { transcode: false, start: 0 })
  const [playing, setPlaying] = useState(false)
  const [position, setPosition] = useState(source.start)
  const lastSaved = useRef(0)
  const [total, setTotal] = useState(track.duration || 0)
  const [drag, setDrag] = useState<number>()
  const [error, setError] = useState('')
  const [waiting, setWaiting] = useState(true)
  const media = useRef<HTMLMediaElement | null>(null)
  const video = track.kind === 'video'
  const Element = video ? 'video' : 'audio'
  const offset = source.transcode && !source.hls ? source.start : 0
  const next = queue.index + 1 < queue.tracks.length
  const length = useRef(total)
  length.current = total
  const { speed, setSpeed } = useSpeed(track, media)
  const chapters = useChapters(track.src)
  // The last position reached by playing or seeking, to tell the two apart.
  const reached = useRef(source.start)
  const [autoplay, setAutoplay] = useAutoplay()
  const following = useFollowing(track.src, !next)
  useEffect(() => {
    if (following && !next) follow(following)
  }, [following, next])
  const upcoming = queue.tracks[queue.index + 1]
  const episodes = isEpisode(track.src) && isEpisode(upcoming?.src)
  const [ended, setEnded] = useState(false)
  const [dismissed, setDismissed] = useState(false)
  const remaining = (total - position) / speed
  // The catalog runtime can be shorter than a file whose length is not known yet.
  const ending = ended || (total > 0 && remaining <= 10 && remaining > -1)
  useEffect(() => {
    if (!ending) setDismissed(false)
  }, [ending])
  // Direct video play waits for the codec check. Audio has no /info endpoint.
  const [checked, setChecked] = useState(!video || source.transcode)
  const known = useRef(false)
  // Switch to transcoding by itself once, and never after the user picks a mode.
  const chosen = useRef(false)
  const switched = useRef(false)
  /** true when direct play was abandoned, so the caller must not report an error. */
  function fallBack(at: number) {
    if (chosen.current || source.transcode) return false
    // A late event from the direct source that was already replaced.
    if (switched.current) return true
    switched.current = true
    const hls = video && !!media.current?.canPlayType('application/vnd.apple.mpegurl')
    setSource({ transcode: true, start: at, hls, auto: true })
    return true
  }

  useEffect(() => {
    if (checked) return
    let done = false
    const controller = new AbortController()
    // A slow probe must not hold up playback. Direct play still falls back.
    const timer = setTimeout(() => controller.abort(), 4000)
    fetch(track.src + '/info', { signal: controller.signal })
      .then((response) => (response.ok ? response.json() : null))
      .then((info) => {
        if (done || !info) return
        if (Number.isFinite(info.duration) && info.duration > 0) {
          known.current = true
          setTotal(info.duration)
        }
        if (media.current && decodable(info, browserProbe(media.current)) === false)
          fallBack(source.start)
      })
      .catch(() => {})
      .finally(() => {
        if (!done) setChecked(true)
      })
    return () => {
      done = true
      clearTimeout(timer)
      controller.abort()
    }
    // Runs once per mounted track.
  }, [])

  useEffect(() => {
    if (media.current) media.current.volume = volume
  }, [volume])

  // An unsupported container may never send loadedmetadata. Ask the server for
  // its duration only when the user actually chooses transcoding.
  useEffect(() => {
    if (!video || !source.transcode || source.hls || known.current) return
    const controller = new AbortController()
    fetch(track.src + '/info', { signal: controller.signal })
      .then((response) => (response.ok ? response.json() : null))
      .then((info) => {
        if (!controller.signal.aborted && Number.isFinite(info?.duration) && info.duration > 0)
          setTotal(info.duration)
      })
      .catch(() => {
        /* Keep the catalog duration or relative seek controls. */
      })
    return () => controller.abort()
  }, [video, source.transcode, source.hls, track.src])

  useEffect(() => {
    function flush() {
      const node = media.current
      if (node && !node.ended && node.currentTime > 0)
        journal.mark(track.src, offset + node.currentTime, source.transcode, length.current)
    }
    window.addEventListener('pagehide', flush)
    return () => window.removeEventListener('pagehide', flush)
  }, [source, offset, journal, track.src])

  function start(node: HTMLMediaElement) {
    setError('')
    node.play().catch((err) => {
      if (node !== media.current || err.name === 'AbortError') return
      if (err.name === 'NotSupportedError' && fallBack(node.currentTime || source.start)) return
      setWaiting(false)
      if (err.name === 'NotAllowedError') setError('Press play to start.')
      else setError('Playback failed. Check the file or try another quality.')
    })
  }
  useEffect(() => {
    // A new server-side seek must stop the previous FFmpeg stream, including
    // when the user closes the player during buffering.
    if (!checked) return
    const node = media.current!
    const url = new URL(track.src, location.origin)
    if (source.transcode) {
      url.searchParams.set('transcode', '1')
      url.searchParams.set('start', String(source.start))
    }
    setPosition(source.start)
    setWaiting(true)
    let closed = false
    let session = ''
    function release() {
      if (!session) return
      void fetch('/api/v1/playback/hls/' + session, {
        method: 'DELETE',
        credentials: 'same-origin',
        headers: { 'X-Hamster': '1' },
        keepalive: true,
        redirect: 'error',
      }).catch(() => {})
      session = ''
    }
    if (source.hls) {
      const [, kind, id] =
        track.src.match(/^\/api\/v1\/playback\/(movie|episode)\/([a-zA-Z0-9_-]+)$/) ?? []
      void fetch('/api/v1/playback/hls', {
        method: 'POST',
        credentials: 'same-origin',
        redirect: 'error',
        headers: { 'Content-Type': 'application/json', 'X-Hamster': '1' },
        body: JSON.stringify({ kind, id }),
      })
        .then(async (r) => {
          if (!r.ok) throw Error()
          const data = await r.json()
          if (!/^[a-f0-9-]{36}$/.test(data.sessionId)) throw Error()
          session = data.sessionId
          if (closed) {
            release()
            return
          }
          setTotal(data.duration)
          node.src = '/api/v1/playback/hls/' + session + '/master.m3u8'
          start(node)
        })
        .catch(() => {
          if (!closed) setSource({ transcode: true, start: source.start, auto: source.auto })
        })
    } else {
      node.src = url.href
      start(node)
    }
    // A file the browser silently cannot demux may never load its first frame.
    const stalled = source.transcode
      ? undefined
      : setTimeout(() => {
          if (node.readyState < 2 && !node.error && !node.paused) fallBack(source.start)
        }, 12000)
    return () => {
      clearTimeout(stalled)
      closed = true
      release()
      if (!node.ended && node.currentTime > 0)
        journal.mark(track.src, offset + node.currentTime, source.transcode, length.current)
      node.pause()
      node.removeAttribute('src')
      node.load()
    }
  }, [source, track.src, journal, offset, checked])

  function seek(value: number) {
    const target = Math.max(0, Math.min(value, total ? Math.max(0, total - 0.1) : value))
    setDrag(undefined)
    setEnded(false)
    reached.current = target
    if (source.transcode && !source.hls) setSource({ transcode: true, start: target })
    else if (media.current && media.current.readyState >= 1) {
      media.current.currentTime = target
      setPosition(target)
    }
  }
  function current() {
    // The element knows a seek that was just requested before the next render does.
    const node = media.current
    return node && node.readyState >= 1 ? offset + node.currentTime : position
  }
  function skip(by: number) {
    seek(current() + by)
  }
  function chapterBack() {
    seek(previousChapter(chapters, current()))
  }
  function chapterForward() {
    const start = nextChapter(chapters, current())
    if (start !== undefined) seek(start)
  }
  function toggle() {
    const node = media.current!
    if (!node.paused) node.pause()
    else if (node.ended || node.error) setSource({ ...source, start: node.ended ? 0 : position })
    else start(node)
  }
  function setCompatible(transcode: boolean) {
    chosen.current = true
    setChecked(true)
    setSource({
      transcode,
      start: position,
      hls: transcode && video && !!media.current?.canPlayType('application/vnd.apple.mpegurl'),
    })
  }
  usePlayerKeys(container, expanded, {
    ' ': toggle,
    'j': () => skip(-10),
    'l': () => skip(10),
    'ArrowLeft': () => skip(-5),
    'ArrowRight': () => skip(5),
    ...(chapters.length && { p: chapterBack, n: chapterForward }),
  })
  const shown = drag ?? position
  const chapter = chapters[chapterAt(chapters, shown)]
  // A headset has two buttons. In an audiobook they move by chapter, then by part.
  const byChapter = !video && chapters.length > 0
  const inside = byChapter && (position > 3 || queue.index === 0)
  const more = byChapter && nextChapter(chapters, position) !== undefined
  useMediaSession({
    title: track.title,
    artist: track.artist || track.subtitle,
    album: track.album,
    art: track.art,
    playing,
    position,
    duration: total,
    speed,
    play: () => {
      if (media.current?.paused) toggle()
    },
    pause: () => media.current?.pause(),
    seek,
    skip,
    previous: inside ? chapterBack : queue.index > 0 ? () => select(queue.index - 1) : undefined,
    next: more ? chapterForward : next ? () => select(queue.index + 1) : undefined,
  })
  return (
    <>
      <Element
        ref={(node) => {
          media.current = node
        }}
        playsInline
        muted={muted}
        aria-label={track.title}
        onLoadedMetadata={(event) => {
          const node = event.currentTarget
          if (!source.transcode || source.hls) {
            if (Number.isFinite(node.duration) && node.duration > 0) setTotal(node.duration)
            if (source.start > 0) node.currentTime = source.start
          }
        }}
        onTimeUpdate={(event) => {
          const node = event.currentTarget
          const elapsed = offset + node.currentTime
          setPosition(elapsed)
          // Seeking a paused player also lands here.
          if (!node.paused) journal.played(track.src)
          const from = reached.current
          reached.current = elapsed
          if (sleep === 'chapter' && chapterEnded(chapters, from, elapsed)) {
            node.pause()
            setSleep(undefined)
          }
          if (!node.ended && node.currentTime > 0 && Date.now() - lastSaved.current > 5000) {
            lastSaved.current = Date.now()
            journal.mark(track.src, elapsed, source.transcode, total)
          }
        }}
        onPlaying={(event) => {
          // Audio decoded but no picture: the video codec is not supported.
          const node = event.currentTarget
          if (video && node instanceof HTMLVideoElement && !node.videoWidth && fallBack(position))
            return
          setPlaying(true)
          setEnded(false)
          setWaiting(false)
          setError('')
        }}
        onWaiting={() => setWaiting(true)}
        onPause={(event) => {
          const node = event.currentTarget
          if (!node.ended && node.currentTime > 0)
            journal.mark(track.src, offset + node.currentTime, source.transcode, total)
          setPlaying(false)
          setWaiting(false)
        }}
        onEnded={(event) => {
          const end = offset + event.currentTarget.currentTime
          journal.mark(track.src, end, source.transcode, total || end, true)
          setEnded(true)
          if (sleep === 'end' || sleep === 'chapter') setSleep(undefined)
          else if (next && !(episodes && (dismissed || !autoplay))) select(queue.index + 1)
        }}
        onError={(event) => {
          if (source.hls) {
            setSource({ transcode: true, start: position, auto: source.auto })
            return
          }
          void checkSession?.().catch(() => {})
          if (!source.transcode && fallBack(position)) return
          setPlaying(false)
          setWaiting(false)
          setError(
            source.transcode
              ? 'Converting the file failed. Check FFmpeg and file access.'
              : 'Playback failed. Check file access or try Compatible quality.'
          )
          // Media elements hide the HTTP status, so ask whether the storage is away.
          const failed = event.currentTarget
          void fetch(track.src, { method: 'HEAD', credentials: 'same-origin', redirect: 'error' })
            .then((response) => {
              if (response.status === 503 && failed === media.current && failed.error)
                setError('The library storage is not responding. Try again when it is back.')
            })
            .catch(() => {})
        }}
      />
      {error && <p role="alert">{error}</p>}
      <div className="deck">
        {episodes && ending && !dismissed && (
          <PlayerUpNext
            title={upcoming.title}
            subtitle={upcoming.subtitle}
            seconds={
              autoplay && !ended && sleep !== 'end' ? Math.max(0, Math.ceil(remaining)) : undefined
            }
            autoplay={autoplay}
            setAutoplay={setAutoplay}
            play={() => select(queue.index + 1)}
            dismiss={() => setDismissed(true)}
          />
        )}
        <div className="now-playing">
          <strong title={track.title}>{track.title}</strong>
          <span>{waiting ? 'Buffering…' : track.subtitle}</span>
          {source.auto && source.transcode && (
            <small className="auto-mode" role="status">
              Compatible quality for this browser
            </small>
          )}
        </div>
        <div className="transport">
          {queue.tracks.length > 1 && (
            <button
              disabled={queue.index === 0}
              className="icon"
              aria-label="Previous"
              onClick={() => select(queue.index - 1)}
            >
              <SkipBack />
            </button>
          )}
          <button
            className="icon"
            aria-label="Back 10 seconds"
            title="Back 10 seconds (j)"
            onClick={() => skip(-10)}
          >
            <RotateCcw />
          </button>
          <button className="primary" aria-label={playing ? 'Pause' : 'Play'} onClick={toggle}>
            {playing ? <Pause /> : <Play />}
          </button>
          <button
            className="icon"
            aria-label="Forward 10 seconds"
            title="Forward 10 seconds (l)"
            onClick={() => skip(10)}
          >
            <RotateCw />
          </button>
          {queue.tracks.length > 1 && (
            <button
              disabled={!next}
              className="icon"
              aria-label="Next"
              onClick={() => select(queue.index + 1)}
            >
              <SkipForward />
            </button>
          )}
        </div>
        <div className="timeline">
          <div className="seek">
            <span>{clock(shown)}</span>
            <span className="seek-bar">
              <input
                type="range"
                min="0"
                max={total || 1}
                step="0.1"
                value={Math.min(total, shown)}
                aria-label="Playback position"
                aria-valuetext={clock(shown) + (chapter ? ' · ' + chapter.title : '')}
                disabled={!total}
                onChange={(e) => setDrag(Number(e.target.value))}
                onPointerUp={(e) => seek(Number(e.currentTarget.value))}
                onPointerCancel={() => setDrag(undefined)}
                onKeyUp={(e) => {
                  if (drag !== undefined) seek(Number(e.currentTarget.value))
                }}
                onBlur={() => {
                  if (drag !== undefined) seek(drag)
                }}
              />
              <ChapterMarks chapters={chapters} total={total} />
            </span>
            <span>{total ? clock(total) : '—'}</span>
          </div>
          <PlayerChapters
            chapters={chapters}
            position={shown}
            seek={seek}
            previous={chapterBack}
            next={chapterForward}
          />
        </div>
        <div className="play-mode playback-modes">
          {video && <Subtitles src={track.src} offset={offset} video={media} />}
          {setSpeed && <PlayerSpeed speed={speed} change={setSpeed} />}
          {(!video || sleep) && (
            <PlayerSleep
              sleep={sleep}
              change={setSleep}
              pause={() => media.current?.pause()}
              chapters={chapters.length > 0}
            />
          )}
          <PlayerQuality compatible={source.transcode} change={setCompatible} />
        </div>
        {children}
      </div>
    </>
  )
}

export type Position = {
  id: string
  itemId?: string | null
  kind: 'stream' | 'movie' | 'episode' | 'audiobook' | 'book'
  /** The title a file belongs to. Set for books. */
  item?: string | null
  title: string
  subtitle?: string
  art?: string
  section: 'albums' | 'movies' | 'tvshows' | 'books'
  at: string
  start: number
  transcode: boolean
  duration?: number | null
  /** Set for episodes. */
  show?: string | null
  seasonNumber?: number | null
  episodeNumber?: number | null
  /** Left off the dashboard: its show was removed there, or the place in an EPUB is too old. */
  hidden?: boolean
  /** Set for EPUBs, whose start is a percentage. */
  place?: string
}
export function playbackPath(i: Position) {
  return '/api/v1/playback/' + i.kind + '/' + i.id
}
function newer(src: string, i: Position, local?: Bookmark) {
  return local && local.updated > Date.parse(i.at)
    ? local
    : {
        src,
        start: i.start,
        updated: Date.parse(i.at),
        transcode: i.transcode,
        place: i.place,
      }
}
/** What a card says: the title, what exactly plays, and how it starts. */
function cardText(i: RowEntry, start: number, place?: string) {
  const code = i.show && i.seasonNumber != null && i.episodeNumber != null && episodeCode(i)
  const left = i.duration && i.duration > start ? minutes(i.duration - start) : undefined
  return {
    name: code ? i.show! : i.title,
    detail: code ? code + ' · ' + i.title : i.subtitle,
    spoken: code ? [i.show, code, i.title].join(' ') : i.title,
    status:
      i.kind === 'book'
        ? place
          ? Math.round(start) + '% read'
          : 'Page ' + start
        : i.next
          ? left
          : left
            ? left + ' left'
            : 'At ' + clock(start),
  }
}

/** Where an entry starts, and how to start it. Shared by the dashboard and TV details. */
export function useEntryPlayer() {
  const { play, journal } = useContext(Commands)!
  /** Undefined for an episode that starts from its beginning. */
  function place(i: RowEntry) {
    const src = playbackPath(i)
    return i.next ? undefined : newer(src, i, journal.find(src))
  }
  function start(i: RowEntry) {
    play({
      index: 0,
      tracks: [
        {
          src: playbackPath(i),
          title: i.title,
          subtitle: i.subtitle || '',
          kind: i.kind === 'stream' || i.kind === 'audiobook' ? 'audio' : 'video',
          duration: i.duration ?? undefined,
          art: i.art,
        },
      ],
      resume: place(i),
    })
  }
  return { place, start, saved: journal.find }
}

/** Every playable row in order, for the menu of a title with a main button of its own. */
export function PlayAll({ item }: { item: ItemDetail }) {
  const { play } = useContext(Commands)!
  const tracks = (item.rows ?? []).flatMap((row) => trackFor(item, row) ?? [])
  if (!tracks.length) return null
  return (
    <button aria-label={'Play all ' + item.title} onClick={() => play({ tracks, index: 0 })}>
      <ListVideo />
      Play all
    </button>
  )
}

export function ContinuePlaying({ context }: { context: Context }) {
  const { request, user, writable, enabled } = context
  const commands = useContext(Commands)!
  const player = useEntryPlayer()
  const cache = useQueryClient()
  const [error, setError] = useState(false)
  const { data } = useQuery({
    queryKey: ['resume', user.id],
    enabled: writable,
    refetchInterval: 30000,
    queryFn: ({ signal }) => request<Position[]>('user/resume', undefined, signal),
  })
  // Refreshed together with the positions, which share the start of its key.
  const { data: next, isLoading } = useQuery({
    queryKey: ['resume', user.id, 'next'],
    enabled: writable && enabled.includes('tvshows'),
    refetchInterval: 60000,
    queryFn: ({ signal }) => request<NextEpisode[]>('user/next', undefined, signal),
  })
  // A card that arrives late in front of the others would start out of view.
  const row = isLoading || !data ? [] : continueRow(data, next)
  const items = row.filter((i) => enabled.includes(i.section))

  function play(i: RowEntry) {
    if (i.kind !== 'book') player.start(i)
    else if (i.item) location.hash = readerRoute(i.item)
  }
  // Removing a card takes the focused button with it. Stay in the row for keyboard users.
  const neighbor = useRef<Element>(null)
  useEffect(() => {
    if (!neighbor.current || document.activeElement !== document.body) return
    neighbor.current.querySelector('button')?.focus()
    neighbor.current = null
  })
  async function remove(i: RowEntry, card: HTMLLIElement | null) {
    neighbor.current = card?.nextElementSibling ?? card?.previousElementSibling ?? null
    setError(false)
    try {
      await request(
        'user/resume',
        {
          userId: user.id,
          id: i.id,
          kind: i.kind,
          start: 0,
          transcode: false,
          hide: i.kind === 'episode',
        },
        undefined,
        'PUT'
      )
      commands.journal.remove(playbackPath(i))
      await cache.invalidateQueries({ queryKey: ['resume', user.id] })
    } catch {
      neighbor.current = null
      setError(true)
    }
  }

  if (!items.length) return null
  return (
    <>
      <DetailStrip variant="recent" title="Continue playing">
        {items.map((i) => {
          const src = playbackPath(i)
          const resume = player.place(i)
          const start = resume?.start ?? 0
          const { name, detail, spoken, status } = cardText(i, start, resume?.place)
          const place = i.kind === 'book' ? bookPlace({ start, place: resume?.place }) : clock(start)
          return (
            <li key={src} className="home-continue">
              <button
                className="resume-title"
                aria-label={
                  i.next
                    ? 'Play next episode ' + spoken
                    : 'Resume ' + spoken + ' at ' + place + (i.duration && i.kind !== 'book' ? ', ' + status : '')
                }
                title={[name, detail].filter(Boolean).join(' · ')}
                onClick={() => play(i)}
              >
                <CatalogCover section={i.section} src={i.art} />
                {i.kind === 'book' ? <BookOpen /> : <Play />}
                {i.next ? (
                  <span className="resume-next">Next episode</span>
                ) : i.duration && i.duration > 0 ? (
                  <progress max={i.duration} value={start} />
                ) : null}
                <strong>{name}</strong>
                {detail && <small>{detail}</small>}
                {status && <small>{status}</small>}
              </button>
              <button
                className="icon"
                aria-label={'Remove ' + name + ' from Continue playing'}
                title="Remove from Continue playing"
                onClick={(event) => void remove(i, event.currentTarget.closest('li'))}
              >
                <X />
              </button>
            </li>
          )
        })}
      </DetailStrip>
      {error && <p role="alert">Couldn’t remove that title. Try again.</p>}
    </>
  )
}
