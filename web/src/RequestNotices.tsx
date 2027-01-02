import { useEffect, useId, useRef, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { BookOpen, Download, Play, X } from 'lucide-react'
import type { Api } from './api'
import { CatalogCover } from './CatalogCover'
import {
  noticeKey,
  noticeText,
  playText,
  type Notice,
  type Notices,
  type Playable,
} from './notices'
import { timeLimit } from './timeLimit'
import { useIdentity } from './identity'
import { readerRoute, usePlayFiles } from './Player'
import type { Context } from './Tools'
import type { Section, User } from './types'
import './request-notices.css'

const queryKey = (user?: User | null) => ['recommendations', user?.id, 'notices']

/** Kept with the account on the server, so every device shows the same ones. */
export function useNotices(request: Api | undefined, user: User | null | undefined) {
  return useQuery({
    queryKey: queryKey(user),
    enabled: !!request && !!user,
    queryFn: ({ signal }) =>
      timeLimit((limited) => request!<Notices>('me/notices', undefined, limited), signal),
    refetchInterval: 60000,
    refetchOnWindowFocus: 'always',
    networkMode: 'always',
    refetchOnReconnect: true,
    // The page says so and offers to try again. The next poll does too.
    retry: false,
  })
}

const without = (old: Notices | undefined, keys: Set<string>) =>
  old && { ...old, items: old.items.filter((i) => !keys.has(noticeKey(i))) }
const markRead = (request: Api, items: Notice[]) =>
  timeLimit((signal) =>
    request('me/notices/read', { requests: items.flatMap((i) => i.requests) }, signal)
  )

/** Clears notices here at once, and on this person's other devices. */
export function useRead(request: Api, user: User) {
  const cache = useQueryClient()
  return async (items: Notice[]) => {
    const keys = new Set(items.map(noticeKey))
    // A list that is still on its way would bring them back.
    await cache.cancelQueries({ queryKey: queryKey(user) })
    cache.setQueryData<Notices>(queryKey(user), (old) => without(old, keys))
    try {
      await markRead(request, items)
      return true
    } catch {
      return false
    } finally {
      void cache.invalidateQueries({ queryKey: queryKey(user) })
    }
  }
}

/** Opening a title answers the question whether it is there. */
export function useReadOnOpen(context: Context | undefined, section: Section, item?: string) {
  const { data } = useNotices(context?.request, context?.user)
  const notice = item
    ? data?.items.find((n) => n.item === item && n.section === section)
    : undefined
  const key = notice && noticeKey(notice)
  const tried = useRef<string>(undefined)
  const cache = useQueryClient()
  useEffect(() => {
    // Once per notice: when the server refuses, the notice stays.
    if (!context?.writable || !notice || tried.current === key) return
    tried.current = key
    void markRead(context.request, [notice])
      .then(() => {
        // Going back must not show it again until the next answer.
        cache.setQueryData<Notices>(queryKey(context.user), (old) =>
          without(old, new Set([noticeKey(notice)]))
        )
        return cache.invalidateQueries({ queryKey: queryKey(context.user) })
      })
      .catch(() => {})
  })
}

export function NoticeBadge({ context }: { context?: Context }) {
  const count = useNotices(context?.request, context?.user).data?.items.length ?? 0
  const { veil } = useIdentity(context, count > 0)
  if (!count) return null
  return (
    <span className="notice-badge" {...veil}>
      {count}
      <span className="sr"> new {count === 1 ? 'answer' : 'answers'} to your requests</span>
    </span>
  )
}

export function PlayRequest({
  play,
  title,
  art,
  item,
  started,
}: {
  play: Playable
  title: string
  art?: string | null
  item?: string | null
  started?: () => void
}) {
  const start = usePlayFiles()
  const [label, spoken] = playText(play, title)
  if (play.kind === 'book' && !play.readable)
    return (
      <a
        className="play-request"
        aria-label={spoken}
        href={'/api/v1/files/books/' + encodeURIComponent(play.files[0].id) + '/download'}
        onClick={started}
      >
        <Download />
        {label}
      </a>
    )
  return (
    <button
      className="primary play-request"
      aria-label={spoken}
      onClick={() => {
        if (play.kind !== 'book') start(play.kind, play.files, art)
        else if (item) location.hash = readerRoute(item)
        started?.()
      }}
    >
      {play.kind === 'book' ? <BookOpen /> : <Play />}
      {label}
    </button>
  )
}

function Row({
  notice,
  writable,
  read,
}: {
  notice: Notice
  writable: boolean
  read: (card: Element | null) => void
}) {
  const { title, section, item, play, answer, reason } = notice
  const row = useRef<HTMLLIElement>(null)
  const cover = (
    <CatalogCover
      src={notice.art}
      section={
        section ??
        ({ movie: 'movies', tv: 'tvshows', album: 'albums', book: 'books' } as const)[
          notice.mediaType
        ]
      }
    />
  )
  const text = (
    <>
      <strong>{title}</strong>
      <span className="notice-text">{noticeText(notice)}</span>
      {answer === 'declined' && reason && <q>{reason}</q>}
    </>
  )
  return (
    <li ref={row} data-answer={answer}>
      {section && item ? (
        <a href={'#/' + section + '/' + item}>
          {cover}
          <span>{text}</span>
        </a>
      ) : (
        <div>
          {cover}
          <span>{text}</span>
        </div>
      )}
      {play && (
        <PlayRequest
          play={play}
          title={title}
          art={notice.art}
          item={item}
          started={() => writable && read(row.current)}
        />
      )}
      {writable && (
        <button
          className="icon"
          aria-label={'Mark ' + title + ' as read'}
          title="Mark as read"
          onClick={() => read(row.current)}
        >
          <X />
        </button>
      )}
    </li>
  )
}

/**
 * What happened to this person's requests since they last looked. One line of fixed height that
 * is there from the start. The list below it only changes when this person asks for it, so an
 * answer that arrives late never moves what they are about to tap. Answers saved from before keep
 * their place, but are not shown until the server has said that they are still this person's.
 */
export function RequestNotices({ context, heading }: { context: Context; heading: string }) {
  const { request, user, writable } = context
  const { data: saved, isError, refetch } = useNotices(request, user)
  const identity = useIdentity(context)
  const { known, veil } = identity
  const data = known ? saved : undefined
  const items = saved?.items ?? []
  const read = useRead(request, user)
  // Already known when the page opens: the list can be part of the first picture.
  const [open, setOpen] = useState<Notice[]>(items)
  const [problem, setProblem] = useState(false)
  const [retrying, setRetrying] = useState(false)
  const [all, showAll] = useState(false)
  const id = useId()
  const status = useRef<HTMLParagraphElement>(null)
  // A row takes its focused button with it. Stay in the list for keyboard users.
  const neighbor = useRef<Element | 'end'>(null)
  useEffect(() => {
    const next = neighbor.current
    neighbor.current = null
    if (!next || document.activeElement !== document.body) return
    if (next !== 'end' && next.isConnected)
      next.querySelector<HTMLElement>('.play-request, .icon')?.focus()
    else status.current?.focus({ preventScroll: true })
  })
  async function clear(notices: Notice[], row?: Element | null) {
    neighbor.current = row?.nextElementSibling ?? row?.previousElementSibling ?? 'end'
    const before = open
    setProblem(false)
    setOpen(before.filter((notice) => !notices.includes(notice)))
    if (await read(notices)) return
    setProblem(true)
    // Put back what was refused, but not what was read in the meantime.
    setOpen((now) => before.filter((notice) => now.includes(notice) || notices.includes(notice)))
  }
  async function tryAgain() {
    if (retrying) return
    setRetrying(true)
    // One after the other: an answer cannot be shown before it is known whose it is.
    if (await identity.check()) await refetch()
    // Without anything new the button is gone, and focus with it.
    neighbor.current = 'end'
    setRetrying(false)
  }
  // A poll tries again on its own. Only an answer ends the message, so the button stays put.
  const unanswered = known ? isError : identity.failed
  const [failed, setFailed] = useState(unanswered && !data)
  if (failed !== (!data && (unanswered || failed))) setFailed(!failed)
  const listed = new Set(open.map(noticeKey))
  const newer = open.length ? items.filter((notice) => !listed.has(noticeKey(notice))) : []
  const count = (n: number) => n + (n === 1 ? ' new answer' : ' new answers')
  const text = failed
    ? retrying
      ? 'Trying again…'
      : 'Couldn’t load new answers'
    : problem
      ? 'Couldn’t mark that as read. Try again.'
      : !data
        ? 'Checking for new answers…'
        : items.length
          ? count(items.length)
          : 'No new answers'
  const shown = all ? open : open.slice(0, 4)
  return (
    <section
      className="request-notices"
      aria-labelledby={id}
      aria-busy={!data && !failed}
      data-new={known && (open.length > 0 || items.length > 0)}
    >
      <div className="notice-head">
        <h2 id={id}>{heading}</h2>
        <p ref={status} role="status" tabIndex={-1} data-problem={failed || problem}>
          {text}
        </p>
        {known && newer.length > 0 && (
          <button onClick={() => setOpen(items)}>Show {newer.length} new</button>
        )}
        {failed ? (
          <button key="action" aria-disabled={retrying} onClick={() => void tryAgain()}>
            Retry
          </button>
        ) : open.length > 0 || items.length > 0 ? (
          <button
            key="action"
            {...veil}
            aria-expanded={open.length > 0}
            onClick={() => {
              setProblem(false)
              setOpen(open.length ? [] : items)
            }}
          >
            {open.length ? 'Hide' : 'Show'}
          </button>
        ) : null}
      </div>
      {open.length > 0 && (
        <div className="notice-body" {...veil}>
          <ul className="notice-list">
            {shown.map((notice) => (
              <Row
                key={notice.id}
                notice={notice}
                writable={writable}
                read={(row) => void clear([notice], row)}
              />
            ))}
          </ul>
          <div className="notice-foot">
            {shown.length < open.length && (
              <button onClick={() => showAll(true)}>Show {open.length - shown.length} more</button>
            )}
            {heading === 'Your requests' && <a href="#/requests">All requests</a>}
            {writable && open.length > 1 && (
              <button onClick={() => void clear(open)}>Mark all read</button>
            )}
          </div>
        </div>
      )}
    </section>
  )
}
