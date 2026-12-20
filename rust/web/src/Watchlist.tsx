import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Bookmark, BookmarkCheck, ArrowUpRight, Send, X, Undo2 } from 'lucide-react'
import type { Api } from './api'
import type { ItemDetail, Section, User } from './types'
import { CatalogCover } from './CatalogCover'
import { StreamingBadges } from './StreamingBadges'
import './watchlist.css'

type Props = {
  request: Api
  writable: boolean
  user: User
  open: (section: Section, id: string) => void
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
  'me/watchlist': 'Your saves are private. Request a title to share it with admins.',
  'me/requests':
    'Admins can see these requests. Moving a title to Saved keeps any shared downloads.',
  'requests/pending':
    'Open a title to request it for the shared library. Use Search to add new titles.',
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
      await cache.invalidateQueries({
        queryKey: user ? ['recommendations', user.id] : ['recommendations'],
      })
    } catch (e) {
      setError((e as Error).message)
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
}: Omit<Props, 'user' | 'open'> & { item: ItemDetail; section: Section; user?: User }) {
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

export default function Watchlist({ request, writable, user, open }: Props) {
  const [page, setPage] = useState<Page>('me/watchlist')
  const [filter, setFilter] = useState('')
  const [offers, setOffers] = useState('')
  const [kind, setKind] = useState('')
  const [sort, setSort] = useState('recent')
  const [limit, setLimit] = useState(48)
  const { data, isLoading, error, refetch } = useQuery({
    queryKey: ['recommendations', user.id, 'watchlist', page],
    queryFn: ({ signal }) => request<{ items: Item[] }>(page, undefined, signal),
  })
  const { change, busy, error: notice, setError } = useChange(request, user)
  const term = filter.trim().toLocaleLowerCase()
  const list = (data?.items ?? []).filter(
    (i) =>
      (!kind || i.mediaType === kind) &&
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
    setLimit(48)
  }
  const saved = page === 'me/watchlist'
  const review = page === 'requests/pending'
  return (
    <section className="watchlist">
      <div className="watch-head">
        <div className="section-tabs" role="group" aria-label="Watchlist">
          {(Object.keys(pages) as Page[])
            .filter((key) => user.isAdmin || key !== 'requests/pending')
            .map((key) => (
              <button
                key={key}
                disabled={busy}
                aria-pressed={key === page}
                onClick={() => {
                  setPage(key)
                  clear()
                  setSort('recent')
                  setError('')
                }}
              >
                {pages[key]}
              </button>
            ))}
        </div>

        {!!data?.items.length && (
          <span role="status">
            {list.length} {list.length === 1 ? 'title' : 'titles'}
          </span>
        )}
      </div>
      <p>{descriptions[page]}</p>
      {!!data?.items.length && (
        <div className="watch-filters">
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
      {error && (
        <p role="alert">
          {error.message}
          <button onClick={() => void refetch()}>Retry</button>
        </p>
      )}
      {notice && <p role="alert">{notice}</p>}
      {isLoading ? (
        <p role="status">Loading…</p>
      ) : data && !list.length ? (
        <div className="watch-blank">
          <Bookmark />
          <h2>
            {term || kind
              ? 'No matches'
              : saved
                ? 'Nothing saved yet'
                : review
                  ? 'No pending requests'
                  : 'No requests yet'}
          </h2>
          {term || kind ? (
            <button onClick={clear}>Clear filters</button>
          ) : saved ? (
            <p>
              Save a title from your library or <a href="#/tools/for-you">browse For you</a>.
            </p>
          ) : review ? (
            <p>New requests appear here until added to the shared queue.</p>
          ) : (
            <p>Request a saved title to share it with an administrator.</p>
          )}
        </div>
      ) : (
        <ul>
          {list.slice(0, limit).map((item) => {
            const name = item.title || 'Untitled'
            const section = sections[item.mediaType]
            const video =
              (item.mediaType === 'movie' || item.mediaType === 'tv') &&
              !review &&
              /^[1-9]\d{0,8}$/.test(item.externalId)
            const showing = offers === target(item)
            const label = item.available
              ? item.mediaType === 'tv'
                ? 'Episodes available'
                : 'Available'
              : item.inQueue
                ? 'Requested'
                : item.id
                  ? 'Missing'
                  : null
            const artwork = <CatalogCover section={section} src={item.posterUrl} />
            return (
              <li key={target(item)}>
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
                    artwork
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
                      item.votes && item.votes + (item.votes === 1 ? ' request' : ' requests'),
                    ]
                      .filter(Boolean)
                      .join(' · ')}
                  </small>
                  {label && (
                    <small className="watch-status" data-available={item.available}>
                      {label}
                    </small>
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
                {writable && saved && !item.available && !item.inQueue && (
                  <button
                    disabled={busy}
                    onClick={() => change('me/requests/' + target(item), 'PUT')}
                  >
                    <Send />
                    Request
                  </button>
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
      {limit < list.length && (
        <button className="watch-more" onClick={() => setLimit(limit + 48)}>
          Show more
        </button>
      )}
    </section>
  )
}
