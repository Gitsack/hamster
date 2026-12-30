import { useEffect, useRef, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Bookmark, BookmarkCheck, ArrowUpRight, Send, X, Undo2 } from 'lucide-react'
import type { Api } from './api'
import type { Context } from './Tools'
import type { ItemDetail, Section, User } from './types'
import { CatalogCover } from './CatalogCover'
import { StreamingBadges } from './StreamingBadges'
import { CoverPreview } from './TrailerButton'
import { Sheet } from './Sheet'
import { countdown } from './releaseDay'
import { DetailHero } from './DetailHero'
import { DeclineRequest } from './DeclineRequest'
import { PlayRequest, RequestNotices, useNotices } from './RequestNotices'
import { Check, Users, Clock3, Play } from 'lucide-react'
import { useIdentity } from './identity'
import './watchlist.css'

type Props = {
  request: Api
  writable: boolean
  user: User
  open: (section: Section, id: string) => void
  mine?: boolean
  context: Context
}
type Target = { mediaType: 'movie' | 'tv' | 'album' | 'book'; externalId: string }
type Saved = Target & { saved: boolean; requested: boolean }
type Item = Target & {
  section: Section | null
  id: string | null
  title: string | null
  year: number | null
  posterUrl: string | null
  genres: string[] | null
  available: boolean
  inQueue: boolean
  votes: number | null
  createdAt: string
  season?: number | null
  releaseDate?: string | null
  requesters?: string[] | null
  episodes?: number | null
  onDisk?: number | null
  progress?: number | null
  status?: string
}
const media = { movie: 'Movie', tv: 'TV show', album: 'Album', book: 'Book' }
const sections = { movie: 'movies', tv: 'tvshows', album: 'albums', book: 'books' } as const
const pages = {
  'me/watchlist': 'Saved',
  'me/requests': 'My requests',
  'requests/pending': 'Admin review',
}
type Page = keyof typeof pages
const descriptions = {
  'me/watchlist': 'Saved titles are private. Request one to share it with administrators.',
  'me/requests':
    'Titles you asked an administrator to add, with their progress. Moving one to Saved keeps any shared download.',
  'requests/pending':
    'Approve a request for the shared library, or decline it to let the requester know. New titles use the default compatible folder and quality profile.',
}
// Approval checks these provider IDs before adding a title. Legacy suggestion
// IDs and unmatched local IDs still need a manual review in Search.
const verifiable = {
  movie: /^[1-9]\d{0,8}$/,
  tv: /^[1-9]\d{0,8}$/,
  album: /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i,
  book: /^\/works\/OL\d{1,20}W$/,
}
function target(item: Target) {
  return item.mediaType + '/' + encodeURIComponent(item.externalId)
}

function useChange(request: Api, user?: User) {
  const cache = useQueryClient()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  async function change(path: string, method: string, body?: object) {
    if (busy) return
    setBusy(true)
    setError('')
    try {
      await request(path, body, undefined, method)
      if (path === 'requests/approve') {
        for (const key of ['library', 'detail', 'missing', 'explore', 'queue', 'activity'])
          void cache.invalidateQueries({ queryKey: [key] })
      }
      // Search and Explore show the same request.
      void cache.invalidateQueries({ queryKey: ['library-status'] })
      await cache.invalidateQueries({
        queryKey: user ? ['recommendations', user.id] : ['recommendations'],
      })
      return true
    } catch (e) {
      setError((e as Error).message)
      return false
    } finally {
      setBusy(false)
    }
  }
  return { busy, error, change, setError }
}

export function SaveItem({
  request,
  writable,
  user,
  item,
  section,
}: Omit<Props, 'user' | 'open' | 'mine' | 'context'> & { item: ItemDetail; section: Section; user?: User }) {
  const path = 'me/library/' + section + '/' + item.id
  const supported = section !== 'artists' && section !== 'authors'
  const { data, error, isFetching } = useQuery({
    queryKey: ['recommendations', user?.id, 'watchlist', path],
    enabled: supported,
    queryFn: ({ signal }) => request<Saved>(path, undefined, signal),
  })
  const change = useChange(request, user)
  if (!supported) return null
  if (error) return <p role="alert">Watchlist unavailable</p>
  if (!data) return <p role="status">Loading watchlist…</p>
  const toggle = () => {
    if (data.requested) return change.change('me/requests/' + target(data), 'DELETE')
    const path = 'watchlist/' + target(data)
    if (data.saved) return change.change(path, 'DELETE')
    return change.change(path, 'PUT', {
      title: Array.from(item.title).slice(0, 255).join(''),
      year: item.year,
      posterUrl: item.posterUrl?.length && item.posterUrl.length <= 512 ? item.posterUrl : null,
      genres: item.genres.slice(0, 20).map((g) => Array.from(g).slice(0, 64).join('')),
    })
  }
  if (!writable)
    return data.saved || data.requested ? (
      <span>{data.saved ? 'Saved' : 'Requested by you'}</span>
    ) : null
  return (
    <>
      <button
        onClick={toggle}
        disabled={change.busy || isFetching}
        aria-pressed={data.saved}
        title={
          data.requested
            ? 'Cancel your request and save privately'
            : data.saved
              ? 'Remove from your watchlist'
              : 'Save to your watchlist'
        }
      >
        {data.saved ? <BookmarkCheck /> : <Bookmark />}
        {data.requested
          ? 'Cancel request and save'
          : data.saved
            ? 'Remove from watchlist'
            : 'Save to watchlist'}
      </button>
      {change.error && <p role="alert">{change.error}</p>}
    </>
  )
}

const labels: Record<string, string> = {
  pending: 'Awaiting approval',
  requested: 'Approved',
  queued: 'Queued',
  importing: 'Importing',
  failed: 'Needs attention',
  paused: 'Paused',
  downloading: 'Downloading',
  available: 'Available',
  declined: 'Declined',
}
function seasonLabel(season: number) {
  return season === -1 ? 'All regular seasons' : season === 0 ? 'Specials' : 'Season ' + season
}
function RequestCard({
  item,
  request,
  options,
  open,
  video,
  submit,
  cancel,
  notice,
  busy,
}: {
  item: Item
  request: Api
  options: boolean
  open: () => void
  video: boolean
  submit: (body: object) => void
  cancel: () => void
  notice: string
  busy: boolean
}) {
  const [season, setSeason] = useState(1)
  const [share, setShare] = useState(false)
  const tv = item.mediaType === 'tv'
  const title = item.title || 'Untitled'
  return (
    <Sheet
      title={options ? 'Request a title' : 'Title details'}
      close={() => {
        if (!busy) cancel()
      }}
    >
      <DetailHero
        section={sections[item.mediaType]}
        title={title}
        image={item.posterUrl}
        request={request}
        year={item.year}
        genres={item.genres ?? undefined}
        tmdbId={video ? item.externalId : undefined}
        notice={notice && <p role="alert">{notice}</p>}
        contents={
          options && (
            <div className="watch-options">
              {tv && (
                <div>
                  <label>
                    <input
                      type="checkbox"
                      checked={season === -1}
                      onChange={(e) => setSeason(e.target.checked ? -1 : 1)}
                    />
                    All regular seasons
                  </label>
                  {season !== -1 && (
                    <label>
                      Season{' '}
                      <input
                        type="number"
                        min={0}
                        max={999}
                        required
                        value={Number.isNaN(season) ? '' : season}
                        onChange={(e) => setSeason(e.target.valueAsNumber)}
                      />{' '}
                      <small>0 for specials</small>
                    </label>
                  )}
                </div>
              )}
              <label>
                <input
                  type="checkbox"
                  checked={share}
                  onChange={(e) => setShare(e.target.checked)}
                />
                Show my display name to administrators for this request
              </label>
              <button
                className="primary"
                disabled={busy || !Number.isInteger(season) || season < -1 || season > 999}
                onClick={() => submit({ season: tv ? season : undefined, share })}
              >
                <Send /> Send request
              </button>
            </div>
          )
        }
      >
        {item.id && <button onClick={open}>Open in library</button>}
      </DetailHero>
    </Sheet>
  )
}

/**
 * Holds the place of the play button until the answers are there, so that it moves nothing when
 * it arrives. Also when they fail to load, because trying again may bring it.
 */
function PlaySlot({ item, waiting }: { item: Item; waiting: boolean }) {
  const ready = item.available || !!item.onDisk
  // Part of an album or audiobook can be there before the whole of it counts as available.
  const maybe = !!item.id && (item.mediaType === 'album' || item.mediaType === 'book')
  if (!ready && !maybe) return null
  return (
    <button className="primary play-request" disabled data-blank={!waiting || !ready}>
      <Play />
      Play
    </button>
  )
}

/** Two lines, and the rest on request. */
function Reason({ text }: { text?: string }) {
  const [open, setOpen] = useState(false)
  if (!text) return <span className="watch-reason">{text === '' && 'No reason given'}</span>
  return (
    <button className="watch-reason" aria-expanded={open} onClick={() => setOpen(!open)}>
      <q>{text}</q>
    </button>
  )
}

export default function Watchlist({ request, writable, user, open, mine, context }: Props) {
  const view = location.hash.split('?')[0].split('/')[3]
  // Bookmarks from before requests had their own page.
  const moved = !mine && view === 'requests'
  useEffect(() => {
    if (moved) location.replace('#/requests')
  }, [moved])
  const page: Page =
    mine || moved
      ? 'me/requests'
      : user.isAdmin && view === 'pending'
        ? 'requests/pending'
        : 'me/watchlist'
  const [dialog, setDialog] = useState<{ item: Item; options: boolean; video: boolean }>()
  const [declining, setDeclining] = useState<Item>()
  const [feedback, message] = useState('')
  const [state, chooseState] = useState('')
  const [filter, setFilter] = useState('')
  const [offers, setOffers] = useState('')
  const [kind, setKind] = useState('')
  const [sort, setSort] = useState('recent')
  const [limit, setLimit] = useState(48)
  const { data, isLoading, error, refetch } = useQuery({
    queryKey: ['recommendations', user.id, 'watchlist', page],
    refetchOnMount: 'always',
    networkMode: 'always',
    refetchOnReconnect: true,
    refetchInterval: page === 'me/watchlist' ? false : 30000,
    queryFn: ({ signal }) => request<{ items: Item[] }>(page, undefined, signal),
  })
  const { change, busy, error: notice, setError } = useChange(request, user)
  const identity = useIdentity(context)
  // Titles saved from before keep their place, but stay hidden until they are surely this person's.
  const hidden = { 'data-unverified': !identity.known, inert: !identity.known }
  const top = useRef<HTMLElement>(null)
  async function checkAgain() {
    // The button is gone then. Keyboard users go on from the top of the list.
    if (await identity.check()) top.current?.focus({ preventScroll: true })
  }
  const asked = page === 'me/requests'
  const answers = useNotices(asked ? request : undefined, user).data?.requests
  const term = filter.trim().toLocaleLowerCase()
  const list = (data?.items ?? []).filter(
    (i) =>
      (!kind || i.mediaType === kind) &&
      (page !== 'me/requests' || !state || i.status === state) &&
      [i.title, i.year, ...(i.genres ?? [])].join(' ').toLocaleLowerCase().includes(term)
  )
  if (sort === 'name')
    list.sort((a, b) => (a.title ?? '').localeCompare(b.title ?? '', undefined, { numeric: true }))
  if (sort === 'oldest') list.reverse()
  if (sort === 'available') list.sort((a, b) => Number(b.available) - Number(a.available))
  if (sort === 'votes') list.sort((a, b) => (b.votes ?? 0) - (a.votes ?? 0))
  function clear() {
    setOffers('')
    setFilter('')
    setKind('')
    chooseState('')
    setLimit(48)
  }
  const saved = page === 'me/watchlist'
  const review = page === 'requests/pending'
  return (
    <section className="watchlist" ref={top} tabIndex={-1} aria-busy={!identity.known && !identity.failed}>
      <div className="watch-head">
        {/* Members reach both pages from the navigation. */}
        {user.isAdmin ? (
          <div className="section-tabs" role="group" aria-label="Watchlist">
            {(Object.keys(pages) as Page[]).map((key) => (
              <button
                key={key}
                disabled={busy}
                aria-pressed={key === page}
                onClick={() => {
                  location.hash =
                    key === 'me/requests'
                      ? '#/requests'
                      : '#/tools/watchlist' + (key === 'requests/pending' ? '/pending' : '')
                  message('')
                  clear()
                  setSort('recent')
                  setError('')
                }}
              >
                {pages[key]}
              </button>
            ))}
          </div>
        ) : (
          <h1>{page === 'me/requests' ? 'My requests' : 'Saved titles'}</h1>
        )}

        {!!data?.items?.length && (
          <span role="status" {...hidden}>
            {list.length} {list.length === 1 ? 'title' : 'titles'}
          </span>
        )}
      </div>
      <p>{descriptions[page]}</p>
      {feedback && <p role="status">{feedback}</p>}
      {page === 'me/requests' && <RequestNotices context={context} heading="Answers" />}
      {!!data?.items?.length && (
        <div className="watch-filters" {...hidden}>
          <input
            type="search"
            aria-label="Filter titles"
            placeholder="Title, year or genre"
            value={filter}
            onChange={(e) => {
              setFilter(e.target.value)
              setLimit(48)
            }}
          />
          <select
            value={kind}
            aria-label="Media type"
            onChange={(e) => {
              setKind(e.target.value)
              setLimit(48)
            }}
          >
            <option value="">All media</option>
            {Object.entries(media).map(([k, label]) => (
              <option key={k} value={k}>
                {label}
              </option>
            ))}
          </select>
          {page === 'me/requests' && (
            <select
              value={state}
              aria-label="Request status"
              onChange={(e) => chooseState(e.target.value)}
            >
              <option value="">All statuses</option>
              {Object.entries(labels).map(([v, n]) => (
                <option key={v} value={v}>
                  {n}
                </option>
              ))}
            </select>
          )}
          <select value={sort} aria-label="Sort titles" onChange={(e) => setSort(e.target.value)}>
            <option value="recent">Newest first</option>
            <option value="oldest">Oldest first</option>
            <option value="name">Name (A–Z)</option>
            {review ? (
              <option value="votes">Most requested</option>
            ) : (
              <option value="available">Available first</option>
            )}
          </select>
        </div>
      )}
      {identity.failed && (
        <p role="alert">
          {identity.checking
            ? 'Trying again…'
            : 'Couldn’t check who is signed in, so these titles stay hidden.'}
          <button
            aria-disabled={identity.checking}
            onClick={() => !identity.checking && void checkAgain()}
          >
            Retry
          </button>
        </p>
      )}
      {error && identity.known && (
        <p role="alert">
          {error.message}
          <button onClick={() => void refetch()}>Retry</button>
        </p>
      )}
      {notice && !dialog && !declining && <p role="alert">{notice}</p>}
      {isLoading ? (
        <p role="status">Loading…</p>
      ) : data && !list.length ? (
        <div className="watch-blank" {...hidden}>
          <Bookmark />
          <h2>
            {term || kind || state
              ? 'No matches'
              : saved
                ? 'Nothing saved yet'
                : review
                  ? 'No pending requests'
                  : 'No requests yet'}
          </h2>
          {term || kind || state ? (
            <button onClick={clear}>Clear filters</button>
          ) : saved ? (
            <p>
              Save a title from your library or <a href="#/tools/for-you">browse For you</a>.
            </p>
          ) : review ? (
            <p>New requests appear here until added to the shared queue.</p>
          ) : (
            <>
              <p>Titles you request appear here with their download progress.</p>
              <a className="empty-action" href="#/tools/discover">
                Find something to request
              </a>
            </>
          )}
        </div>
      ) : (
        <ul {...hidden}>
          {list.slice(0, limit).map((item) => {
            const name = item.title || 'Untitled'
            const section = sections[item.mediaType]
            const video =
              (item.mediaType === 'movie' || item.mediaType === 'tv') &&
              /^[1-9]\d{0,8}$/.test(item.externalId)
            const showing = offers === target(item)
            const label = review
              ? null
              : item.status
                ? // A saved title may be wanted without this person ever asking for it.
                  saved && item.status === 'requested'
                  ? 'Requested'
                  : labels[item.status]
                : item.available
                  ? 'Available'
                  : item.inQueue
                    ? 'Requested'
                    : null
            const answer = answers?.[item.mediaType + '/' + item.externalId]
            const date = countdown(item.releaseDate)
            const approve = item.id || verifiable[item.mediaType].test(item.externalId)
            const canRequest = (!item.available && !item.inQueue) || item.mediaType === 'tv'
            const requestOptions = () => {
              setError('')
              setDialog({ item, video, options: true })
            }
            const artwork = <CatalogCover section={section} src={item.posterUrl} />
            return (
              <li key={target(item) + '/' + item.season}>
                <div className="watch-art">
                  {item.section && item.id ? (
                    <button
                      className="watch-open"
                      aria-label={'Open ' + name}
                      onClick={() => open(item.section!, item.id!)}
                    >
                      {artwork}
                    </button>
                  ) : (
                    <button
                      className="watch-open"
                      aria-label={'Preview ' + name}
                      onClick={() => setDialog({ item, video, options: false })}
                    >
                      {artwork}
                    </button>
                  )}
                  {video && (
                    <CoverPreview
                      request={request}
                      section={item.mediaType === 'movie' ? 'movies' : 'tvshows'}
                      id={item.externalId}
                      title={name}
                      openDetails={() => setDialog({ item, video, options: false })}
                    />
                  )}
                  {video && (
                    <button
                      className="watch-providers"
                      aria-label={'Streaming options for ' + name}
                      aria-expanded={showing}
                      onClick={() => setOffers(showing ? '' : target(item))}
                    >
                      <StreamingBadges
                        request={request}
                        kind={item.mediaType}
                        id={item.externalId}
                        title={name}
                      />
                    </button>
                  )}
                  {item.status === 'downloading' && item.progress != null && (
                    <progress
                      value={item.progress}
                      max={100}
                      aria-label={'Download progress for ' + name}
                    />
                  )}
                  {writable && saved && (
                    <button
                      className="watch-remove"
                      disabled={busy}
                      aria-label={'Remove ' + name}
                      title="Remove from watchlist"
                      onClick={() => change('watchlist/' + target(item), 'DELETE')}
                    >
                      <X />
                    </button>
                  )}
                </div>
                <div className="watch-caption">
                  <strong title={name}>{name}</strong>
                  <small>
                    {[
                      media[item.mediaType],
                      item.year,
                      item.season != null && seasonLabel(item.season),
                      item.votes && item.votes + (item.votes === 1 ? ' request' : ' requests'),
                    ]
                      .filter(Boolean)
                      .join(' · ')}
                  </small>
                  {!!item.episodes && (
                    <small>
                      {item.onDisk} of {item.episodes} episodes on disk
                    </small>
                  )}
                  {!!item.requesters?.length && (
                    <small className="watch-status-line">
                      <Users />
                      {item.requesters.join(', ')}
                    </small>
                  )}
                  {date && !item.available && (
                    <small className="watch-status-line">
                      <Clock3 />
                      {date}
                    </small>
                  )}
                  {label && (
                    <small
                      className="watch-status"
                      data-available={item.available}
                      data-status={review ? undefined : item.status}
                    >
                      {label}
                      {item.status === 'downloading' && item.progress != null
                        ? ' · ' + Math.round(item.progress) + '%'
                        : ''}
                    </small>
                  )}
                  {asked && item.status === 'declined' && (
                    <Reason text={answers && (answer?.reason ?? '')} />
                  )}
                </div>
                {video && showing && (
                  <StreamingBadges
                    request={request}
                    kind={item.mediaType}
                    id={item.externalId}
                    title={name}
                    detailed
                  />
                )}
                {writable && saved && canRequest && (
                  <button disabled={busy} onClick={requestOptions}>
                    <Send />
                    Request
                  </button>
                )}
                {answer?.play ? (
                  <PlayRequest
                    play={answer.play}
                    title={name}
                    art={item.posterUrl}
                    item={item.id}
                  />
                ) : (
                  asked && <PlaySlot item={item} waiting={!answers} />
                )}
                {writable && !saved && !review && (
                  <button
                    disabled={busy}
                    onClick={() => change('me/requests/' + target(item), 'DELETE')}
                  >
                    <Undo2 />
                    Move to saved
                  </button>
                )}
                {review && writable && approve && (
                  <button
                    className="primary"
                    disabled={busy}
                    onClick={async () => {
                      message('')
                      if (
                        await change('requests/approve', 'POST', {
                          mediaType: item.mediaType,
                          externalId: item.externalId,
                          id: item.id,
                          season: item.season,
                          title: name,
                          year: item.year,
                        })
                      )
                        message(name + ' approved.')
                    }}
                  >
                    <Check />
                    Approve
                  </button>
                )}
                {review && writable && (
                  <button
                    disabled={busy}
                    aria-haspopup="dialog"
                    onClick={() => {
                      message('')
                      setError('')
                      setDeclining(item)
                    }}
                  >
                    <X />
                    Decline
                  </button>
                )}
                {review && !item.id && (
                  <a
                    className="watch-search"
                    href={'#/tools/discover/' + section + '?q=' + encodeURIComponent(name)}
                  >
                    <ArrowUpRight />
                    Search
                  </a>
                )}
              </li>
            )
          })}
        </ul>
      )}
      {dialog && (
        <RequestCard
          {...dialog}
          request={request}
          notice={notice}
          busy={busy}
          cancel={() => setDialog(undefined)}
          open={() => {
            if (dialog.item.id) open(sections[dialog.item.mediaType], dialog.item.id)
          }}
          submit={async (body) => {
            message('')
            if (await change('me/requests/' + target(dialog.item), 'PUT', body)) {
              message((dialog.item.title || 'Title') + ' requested.')
              setDialog(undefined)
            }
          }}
        />
      )}
      {declining && (
        <DeclineRequest
          title={declining.title || 'Untitled'}
          people={declining.votes ?? 1}
          busy={busy}
          error={notice}
          close={() => {
            setDeclining(undefined)
            setError('')
          }}
          decline={async (reason) => {
            const { mediaType, externalId, season, title } = declining
            const body = { mediaType, externalId, season, ...(reason && { reason }) }
            if (await change('requests/decline', 'POST', body)) {
              message((title || 'Untitled') + ' declined.')
              setDeclining(undefined)
            }
          }}
        />
      )}
      {limit < list.length && (
        <button className="watch-more" {...hidden} onClick={() => setLimit(limit + 48)}>
          Show more
        </button>
      )}
    </section>
  )
}
