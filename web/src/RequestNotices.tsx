import { useEffect, useId, useRef, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { BookOpen, Download, Play, X } from 'lucide-react'
import type { Api } from './api'
import { CatalogCover } from './CatalogCover'
import { noticeKey, noticeText, playText, type Notice, type Notices, type Playable } from './notices'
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
    queryFn: ({ signal }) => request!<Notices>('me/notices', undefined, signal),
    refetchInterval: 60000,
    refetchOnWindowFocus: 'always',
    // An older server has no notices. That is no reason to break a page.
    retry: false,
  })
}

/** Clears notices here at once, and on this person's other devices. */
export function useRead(request: Api, user: User) {
  const cache = useQueryClient()
  return async (items: Notice[]) => {
    const keys = new Set(items.map(noticeKey))
    // A list that is still on its way would bring them back.
    await cache.cancelQueries({ queryKey: queryKey(user) })
    cache.setQueryData<Notices>(
      queryKey(user),
      (old) => old && { ...old, items: old.items.filter((i) => !keys.has(noticeKey(i))) }
    )
    try {
      await request('me/notices/read', { requests: items.flatMap((i) => i.requests) })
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
    void context
      .request('me/notices/read', { requests: notice.requests })
      .then(() => cache.invalidateQueries({ queryKey: queryKey(context.user) }))
      .catch(() => {})
  })
}

export function NoticeBadge({ context }: { context?: Context }) {
  const count = useNotices(context?.request, context?.user).data?.items.length ?? 0
  if (!count) return null
  return (
    <span className="notice-badge">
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

/** What happened to this person's requests since they last looked. */
export function RequestNotices({ context, heading }: { context: Context; heading: string }) {
  const { request, user, writable } = context
  const items = useNotices(request, user).data?.items ?? []
  const read = useRead(request, user)
  const [failed, setFailed] = useState(false)
  const [all, showAll] = useState(false)
  const id = useId()
  const status = useRef<HTMLParagraphElement>(null)
  // A row takes its focused button with it. Stay in the list for keyboard users.
  const neighbor = useRef<Element | 'end'>(null)
  useEffect(() => {
    if (!neighbor.current || document.activeElement !== document.body) return
    const next = neighbor.current
    neighbor.current = null
    if (next !== 'end' && next.isConnected)
      next.querySelector<HTMLElement>('.play-request, .icon')?.focus()
    else status.current?.focus()
  })
  async function clear(notices: Notice[], row?: Element | null) {
    neighbor.current = row?.nextElementSibling ?? row?.previousElementSibling ?? 'end'
    setFailed(false)
    setFailed(!(await read(notices)))
  }
  const shown = all ? items : items.slice(0, 4)
  return (
    <div className="request-notices" data-empty={!items.length}>
      <p ref={status} role="status" tabIndex={-1} className="sr">
        {items.length
          ? items.length + (items.length === 1 ? ' new answer' : ' new answers') + ' to your requests'
          : ''}
      </p>
      {items.length > 0 && (
        <section aria-labelledby={id}>
          <div className="notice-head">
            <h2 id={id}>{heading}</h2>
            {heading !== 'New' && <a href="#/requests">All requests</a>}
            {writable && items.length > 1 && (
              <button onClick={() => void clear(items)}>Mark all read</button>
            )}
          </div>
          <ul>
            {shown.map((notice) => (
              <Row
                key={notice.id}
                notice={notice}
                writable={writable}
                read={(row) => void clear([notice], row)}
              />
            ))}
          </ul>
          {shown.length < items.length && (
            <button className="notice-more" onClick={() => showAll(true)}>
              Show {items.length - shown.length} more
            </button>
          )}
        </section>
      )}
      {failed && <p role="alert">Couldn’t mark that as read. Try again.</p>}
    </div>
  )
}
