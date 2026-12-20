import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Bookmark, BookmarkCheck, ArrowUpRight, Send, X, Undo2 } from 'lucide-react'
import type { Api } from './api'
import type { ItemDetail, Section, User } from './types'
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
  available: boolean
  inQueue: boolean
  votes: number | null
  createdAt: string
}
const media = { movie: 'Movie', tv: 'TV show', album: 'Album', book: 'Book' }
const pages = {
  'me/watchlist': 'Saved',
  'me/requests': 'My requests',
  'requests/pending': 'Admin review',
}
type Page = keyof typeof pages
const descriptions = {
  'me/watchlist':
    'Only you can see your saves. Requesting moves a title to My requests and shares the title with admins.',
  'me/requests':
    'Admins can see requested titles and counts. Moving a title back to Saved leaves shared downloads unchanged.',
  'requests/pending':
    'Open a title to request it for the shared library. For titles outside the library, use Discover.',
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
  if (error) return <span role="alert">Watchlist unavailable</span>
  if (!data) return null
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
        {data.requested ? 'Move to saved' : data.saved ? 'Saved' : 'Save'}
      </button>
      {change.error && <span role="alert">{change.error}</span>}
    </>
  )
}

export default function Watchlist({ request, writable, user, open }: Props) {
  const [page, setPage] = useState<Page>('me/watchlist')
  const [filter, setFilter] = useState('')
  const { data, isLoading, error } = useQuery({
    queryKey: ['recommendations', user.id, 'watchlist', page],
    queryFn: ({ signal }) => request<{ items: Item[] }>(page, undefined, signal),
  })
  const { change, busy, error: notice, setError } = useChange(request, user)
  const list = (data?.items ?? []).filter((i) =>
    (i.title ?? '').toLocaleLowerCase().includes(filter.trim().toLocaleLowerCase())
  )
  const saved = page === 'me/watchlist'
  const review = page === 'requests/pending'
  return (
    <section className="watchlist">
      <div className="watch-head">
        <div>
          {(Object.keys(pages) as Page[])
            .filter((key) => user.isAdmin || key !== 'requests/pending')
            .map((key) => (
              <button
                key={key}
                aria-pressed={key === page}
                onClick={() => {
                  setPage(key)
                  setFilter('')
                  setError('')
                }}
              >
                {pages[key]}
              </button>
            ))}
        </div>
        <input
          type="search"
          aria-label="Filter titles"
          placeholder="Filter titles"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
        />
      </div>
      <p>{descriptions[page]}</p>
      {(error || notice) && <p role="alert">{error?.message || notice}</p>}
      {isLoading ? (
        <p role="status">Loading…</p>
      ) : data && !list.length ? (
        <div className="watch-blank">
          <Bookmark />
          <h2>
            {filter
              ? 'No matches'
              : saved
                ? 'Nothing saved yet'
                : review
                  ? 'No pending requests'
                  : 'No requests yet'}
          </h2>
          <p>
            {filter
              ? 'Try a different title.'
              : saved
                ? 'Save titles from your library or For you.'
                : review
                  ? 'New requests appear here until added to the shared queue.'
                  : 'Move a saved title here to ask an admin for it.'}
          </p>
        </div>
      ) : (
        <ul>
          {list.map((item) => {
            const name = item.title || 'Untitled'
            const available = item.available
              ? item.mediaType === 'tv'
                ? 'Episodes available'
                : 'Available'
              : item.inQueue
                ? 'Requested in library'
                : item.id
                  ? 'Missing'
                  : 'Outside library'
            return (
              <li key={target(item)}>
                <div>
                  <strong>{name}</strong>
                  <p>
                    {[
                      media[item.mediaType],
                      item.year,
                      available,
                      item.votes && item.votes + (item.votes === 1 ? ' request' : ' requests'),
                    ]
                      .filter(Boolean)
                      .join(' · ')}
                  </p>
                </div>
                <div>
                  {item.section && item.id && (
                    <button
                      aria-label={'Open ' + name}
                      onClick={() => open(item.section!, item.id!)}
                    >
                      <ArrowUpRight />
                      Open
                    </button>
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
                  {writable && saved && (
                    <button
                      disabled={busy}
                      aria-label={'Remove ' + name}
                      title="Remove from watchlist"
                      onClick={() => change('watchlist/' + target(item), 'DELETE')}
                    >
                      <X />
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
                </div>
              </li>
            )
          })}
        </ul>
      )}
    </section>
  )
}
