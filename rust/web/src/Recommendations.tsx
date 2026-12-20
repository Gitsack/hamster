import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Bookmark,
  BookmarkMinus,
  EyeOff,
  SlidersHorizontal,
  RefreshCw,
  RotateCcw,
  SkipForward,
  Image as Artwork,
} from 'lucide-react'
import type { Api } from './api'
import type { User } from './types'
import './recommendations.css'
import { Deck, StartStage, types, type Card, type Kind, type Decision } from './Deck'
import { Services, VideoDetails } from './Related'

const tabs = {
  'for-you': 'For you',
  'watchlist': 'Watchlist',
  'recommendations/movies': 'Movies',
  'recommendations/tv': 'TV',
  'for-you/lists/skipped': 'Skipped',
}
const modes = {
  'for-you': 'Personalized',
  'new': 'New releases',
  'classics': 'Classics',
  'top-rated': 'Top rated',
}
type Results = {
  counts?: Partial<Record<Kind, number>>
  signals?: { sources?: { state: string; detail?: string }[]; requests?: number }
  cards?: Card[]
  items?: Card[]
  mode?: string
  builtAt?: string
  enabledTypes?: Kind[]
  preferences?: { types?: Kind[] | null }
}
type Props = { request: Api; writable: boolean; user: User; compact?: boolean }
function Cover({ item }: { item: Card }) {
  const [failed, setFailed] = useState(false)
  const url = item.posterUrl
  return (
    <div className="rec-cover">
      {url && !failed && /^https?:\/\//i.test(url) ? (
        <img
          alt=""
          loading="lazy"
          referrerPolicy="no-referrer"
          src={url}
          onError={() => setFailed(true)}
        />
      ) : (
        <Artwork />
      )}
    </div>
  )
}

export default function Recommendations({ request, writable, user, compact = false }: Props) {
  const cache = useQueryClient()
  const [page, setPage] = useState<keyof typeof tabs>(
    !compact && location.hash.endsWith('/skipped') ? 'for-you/lists/skipped' : 'for-you'
  )
  const [matching, setMatching] = useState(false)
  const [customize, setCustomize] = useState(false)
  const [list, setList] = useState(false)
  const [undo, setUndo] = useState<Card>()
  const [link, setLink] = useState('')
  const [mode, setMode] = useState('')
  const [type, setType] = useState('')
  const [refreshing, setRefreshing] = useState(false)
  const [notice, setNotice] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [detail, setDetail] = useState('')
  const [availability, setAvailability] = useState<Record<string, string>>({})
  const browsing = page === 'recommendations/movies' || page === 'recommendations/tv'
  const personal = page === 'for-you'
  const saved = page === 'watchlist'
  const path = page + (personal && mode ? '?mode=' + mode : '')
  const account = ['recommendations', user.id]
  const {
    data,
    isLoading,
    error: loadError,
  } = useQuery({
    queryKey: [...account, path],
    refetchOnWindowFocus: !matching,
    refetchOnReconnect: !matching,
    queryFn: async ({ signal }): Promise<Results> => {
      if (!browsing) return request<Results>(path, undefined, signal)
      const feed = await request<{ lanes: { items: (Card & { tmdbId: number })[] }[] }>(
        path,
        undefined,
        signal
      )
      const mediaType = page === 'recommendations/movies' ? 'movie' : 'tv'
      const unique = new Map<number, Card>()
      for (const row of feed.lanes.flatMap((l) => l.items)) {
        if (!unique.has(row.tmdbId))
          unique.set(row.tmdbId, {
            ...row,
            mediaType,
            key: mediaType + ':' + row.tmdbId,
            externalId: String(row.tmdbId),
          })
      }
      return { cards: Array.from(unique.values()) }
    },
  })
  const cards = (data?.cards ?? data?.items ?? []).filter(
    (card) => !type || card.mediaType === type
  )
  const videos = cards
    .filter((c) => ['movie', 'tv'].includes(c.mediaType) && /^[1-9]\d*$/.test(c.externalId))
    .slice(0, 12)
  async function checkStreaming() {
    setBusy(true)
    setError('')
    setNotice('')
    setLink('')
    setUndo(undefined)
    try {
      const names: Record<string, string> = {}
      for (const kind of ['movie', 'tv']) {
        const tmdbIds = videos.filter((c) => c.mediaType === kind).map((c) => c.externalId)
        if (!tmdbIds.length) continue
        const batch = await request<{ providers: Record<string, { name: string }[]> }>(
          'watch-providers/batch',
          { type: kind, tmdbIds }
        )
        for (const [id, services] of Object.entries(batch.providers))
          names[kind + ':' + id] = services.map((s) => s.name).join(' · ')
      }
      setAvailability(names)
      setNotice(
        Object.keys(names).length +
          ' of ' +
          videos.length +
          ' checked titles have offers on selected services. Availability by JustWatch.'
      )
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  async function refresh() {
    if (!writable || busy || !data?.mode) return
    setBusy(true)
    setRefreshing(true)
    setError('')
    setNotice('')
    setLink('')
    setUndo(undefined)
    try {
      const result = await request<{ warnings: string[]; updated: string[] }>('for-you/refresh', {
        mode: data.mode,
      })
      await cache.invalidateQueries({ queryKey: account })
      setNotice('Refreshed ' + result.updated.map((k) => types[k as Kind]).join(', ') + '.')
      setError(result.warnings.join(' '))
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
      setRefreshing(false)
    }
  }
  async function write(endpoint: string, method: string, body?: object) {
    if (!writable || busy) return
    setBusy(true)
    setError('')
    try {
      setNotice('')
      setLink('')
      setUndo(undefined)
      const result = await request<{ id?: string }>(endpoint, body, undefined, method)
      await cache.invalidateQueries({ queryKey: account })
      await cache.invalidateQueries({ queryKey: ['similar'] })
      return result ?? {}
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  function act(card: Card, action: Decision | 'remove' | 'undo') {
    const { mediaType, externalId, title, posterUrl, year, genres } = card
    const target = mediaType + '/' + encodeURIComponent(externalId)
    const details = { title, posterUrl, year, genres: genres?.slice(0, 20) ?? [] }
    if (action === 'request')
      return write('for-you/request', 'POST', { mediaType, externalId, mode: data?.mode })
    if (action === 'skip')
      return write('for-you/feedback', 'POST', {
        mediaType,
        externalId,
        action: 'skipped',
        ...details,
      })
    if (action === 'save') return write('watchlist/' + target, 'PUT', details)
    return write((action === 'undo' ? 'for-you/feedback/' : 'watchlist/') + target, 'DELETE')
  }
  const signals = data?.signals
  const basis =
    signals?.sources?.filter((s) => s.state === 'active' && s.detail).map((s) => s.detail) ?? []
  if (signals?.requests) basis.push(signals.requests + ' requests here')
  const choices = data?.preferences?.types ?? []
  const enabled = data?.enabledTypes ?? []
  function pick(kind?: Kind) {
    const next = !kind
      ? []
      : choices.includes(kind)
        ? choices.filter((k) => k !== kind)
        : [...choices, kind]
    void write('for-you/preferences', 'PUT', { types: next.length === enabled.length ? [] : next })
  }
  async function decide(card: Card, action: Decision) {
    if (busy) return
    const result = await act(card, action)
    if (!result) return
    const label = { skip: 'Skipped', save: 'Saved', request: 'Requested' }[action]
    setNotice(label + ' ' + card.title)
    if (action !== 'request') setUndo(card)
    else {
      const section = { movie: 'movies', tv: 'tvshows', album: 'albums', book: 'books' }[
        card.mediaType
      ]
      setLink(result.id ? '#/' + section + '/' + result.id : '#/tools/watchlist')
      void cache.invalidateQueries({ queryKey: ['library', user.id] })
      void cache.invalidateQueries({ queryKey: ['dashboard', user.id] })
    }
  }
  const swipe = personal && !list && writable
  return (
    <section className="rec-view" aria-label="Personal recommendations">
      {!compact && (
        <div className="rec-bar">
          <div className="rec-tabs">
            {(Object.keys(tabs) as (keyof typeof tabs)[]).map((key) => (
              <button
                key={key}
                disabled={busy}
                aria-pressed={page === key}
                onClick={() => {
                  setNotice('')
                  setPage(key)
                  setError('')
                  setType('')
                  setDetail('')
                  setAvailability({})
                }}
              >
                {tabs[key]}
              </button>
            ))}
          </div>
          {personal && writable && (
            <button disabled={busy} onClick={() => setList(!list)}>
              {list ? 'Swipe cards' : 'List view'}
            </button>
          )}
          {!personal && !browsing && (
            <select
              aria-label="Filter by media"
              value={type}
              onChange={(e) => setType(e.target.value)}
            >
              <option value="">All media</option>
              {Object.entries(types).map(([key, title]) => (
                <option key={key} value={key}>
                  {title}
                </option>
              ))}
            </select>
          )}
        </div>
      )}
      {personal && (
        <>
          <div className="deck-controls">
            <div className="match-heading">
              <h2>{compact ? <a href="#/tools/for-you">For you</a> : 'Your picks'}</h2>
              {!!basis.length && <small>{basis.join(' · ')}</small>}
            </div>
            {compact && (
              <>
                <button
                  title="Customize picks"
                  aria-label="Customize picks"
                  aria-expanded={customize}
                  onClick={() => setCustomize(!customize)}
                >
                  <SlidersHorizontal />
                </button>
                <a
                  href="#/tools/for-you/skipped"
                  aria-label="Skipped titles"
                  title="Skipped titles"
                >
                  <EyeOff />
                  <span>Skipped</span>
                </a>
                <a href="#/tools/watchlist" aria-label="Watchlist" title="Watchlist">
                  <Bookmark />
                </a>
              </>
            )}
            {writable && (
              <button
                aria-label="Build a fresh deck"
                disabled={busy || !data?.mode}
                onClick={refresh}
                title="Refresh enabled catalogs. Personalized results may send a saved or requested TMDB ID per video type."
              >
                <RefreshCw />
                {refreshing && 'Refreshing…'}
              </button>
            )}
          </div>
          {(!compact || customize) && (
            <div className="deck-filter-row">
              {writable && data && (
                <div className="deck-kinds" role="group" aria-label="Show these types">
                  <button disabled={busy} aria-pressed={!choices.length} onClick={() => pick()}>
                    All{' '}
                    <span>
                      {data.counts
                        ? Object.values(data.counts).reduce((a, b) => a + b, 0)
                        : !choices.length
                          ? cards.length
                          : ''}
                    </span>
                  </button>
                  {enabled.map((kind) => (
                    <button
                      key={kind}
                      aria-pressed={choices.includes(kind)}
                      disabled={busy}
                      onClick={() => pick(kind)}
                    >
                      {{ movie: 'Movies', tv: 'TV', album: 'Music', book: 'Books' }[kind]}
                      <span>
                        {data.counts?.[kind] ??
                          (!choices.length || choices.includes(kind)
                            ? cards.filter((c) => c.mediaType === kind).length
                            : '')}
                      </span>
                    </button>
                  ))}
                </div>
              )}
              <select
                aria-label="Recommendation mode"
                disabled={busy}
                value={mode || data?.mode || 'for-you'}
                onChange={(event) => {
                  const choice = event.target.value
                  setNotice('')
                  if (writable) void write('for-you/preferences', 'PUT', { mode: choice })
                  else setMode(choice)
                }}
              >
                {Object.entries(modes).map(([key, title]) => (
                  <option key={key} value={key}>
                    {title}
                  </option>
                ))}
              </select>
            </div>
          )}
        </>
      )}
      {error || loadError ? <p role="alert">{error || loadError?.message}</p> : null}
      {isLoading && <p role="status">Loading…</p>}
      {compact && !writable && <a href="#/tools/for-you">Browse suggestions in read-only mode</a>}
      {swipe &&
        data &&
        (cards.length ? (
          !matching ? (
            <StartStage cards={cards} start={() => setMatching(true)} />
          ) : (
            <Deck
              key={cards[0].key}
              card={cards[0]}
              next={cards[1]}
              remaining={cards.length}
              busy={busy}
              decide={(choice) => decide(cards[0], choice)}
              request={request}
              admin={user.isAdmin}
              streaming={availability[cards[0].key]}
            />
          )
        ) : (
          <div className="rec-empty">
            <h2>{data.builtAt ? 'You’re caught up' : 'Find your first pick'}</h2>
            <p>Refresh to check the selected catalogs, or try another mode.</p>
            <button onClick={refresh} disabled={busy}>
              <RefreshCw />
              Build a fresh deck
            </button>
          </div>
        ))}
      <div className="deck-result">
        <span role="status">{busy && !refreshing ? 'Updating…' : notice}</span>
        {notice && undo && (
          <button disabled={busy} onClick={() => void act(undo, 'undo')}>
            <RotateCcw />
            Undo
          </button>
        )}
        {notice && link && <a href={link}>Open</a>}
      </div>
      {!compact && (
        <>
          {personal && writable && (
            <p className="rec-note">
              Refresh checks selected catalogs. Personalized results may send one saved or requested
              TMDB ID per video type.
            </p>
          )}
          <Services request={request} writable={writable} />
          <div className="rec-actions">
            {videos.length > 0 && writable && (
              <button disabled={busy} onClick={checkStreaming}>
                Check streaming · first {videos.length} titles
              </button>
            )}
            {writable && (page === 'for-you/lists/skipped' || saved) && cards.length > 0 && (
              <button
                disabled={busy}
                onClick={() => {
                  if (
                    window.confirm(
                      saved
                        ? 'Clear your entire watchlist across all media?'
                        : 'Clear all skipped titles across all media?'
                    )
                  )
                    void write(saved ? 'for-you/lists/saved' : page, 'DELETE')
                }}
              >
                {saved ? 'Clear watchlist' : 'Clear skipped titles'}
              </button>
            )}
          </div>
        </>
      )}
      {!swipe && (!compact || writable) && data && (
        <>
          <p className="rec-note">
            {personal && data.builtAt
              ? 'Recommendations from ' + new Date(data.builtAt).toLocaleDateString() + ' · '
              : ''}
            {writable ? 'Only you can see your saves and skips.' : 'Your lists are read only.'}
          </p>
          {!cards.length ? (
            <div className="rec-empty">
              <Bookmark />
              <h2>
                {browsing
                  ? 'No suggestions available'
                  : type
                    ? 'No matches'
                    : personal
                      ? 'No suggestions available'
                      : saved
                        ? 'Your watchlist is empty'
                        : 'No skipped titles'}
              </h2>
              <p>
                {browsing
                  ? 'Try another catalog.'
                  : type
                    ? 'Try another media type.'
                    : personal
                      ? writable
                        ? 'Refresh to find titles, or try a different mode.'
                        : 'Try a different mode or revisit skipped titles.'
                      : saved
                        ? 'Save a title from For you to keep it here.'
                        : 'Titles you skip in For you will appear here.'}
              </p>
            </div>
          ) : (
            <ul className="rec-list">
              {cards.map((card) => (
                <li key={card.key}>
                  <Cover item={card} />
                  <div className="rec-body">
                    <small>
                      {[types[card.mediaType], card.subtitle, card.year]
                        .filter(Boolean)
                        .join(' · ')}
                    </small>
                    <h2>{card.title || 'Untitled'}</h2>
                    {card.reason && <p>{card.reason}</p>}
                    {card.overview && <p className="rec-summary">{card.overview}</p>}
                    {card.inLibrary && <small>In library</small>}
                    {availability[card.key] && <small>{availability[card.key]}</small>}
                    {['movie', 'tv'].includes(card.mediaType) &&
                      /^[1-9]\d*$/.test(card.externalId) && (
                        <div>
                          <button
                            aria-expanded={detail === card.key}
                            onClick={() => setDetail(detail === card.key ? '' : card.key)}
                          >
                            Cast &amp; streaming {detail === card.key ? '−' : '+'}
                          </button>
                          {detail === card.key && (
                            <VideoDetails
                              request={request}
                              kind={card.mediaType}
                              id={card.externalId}
                              title={card.title}
                            />
                          )}
                        </div>
                      )}
                    {writable && (
                      <div className="rec-actions">
                        {saved || card.saved ? (
                          <button disabled={busy} onClick={() => act(card, 'remove')}>
                            <BookmarkMinus />
                            Remove
                          </button>
                        ) : (
                          <>
                            {personal && (
                              <button disabled={busy} onClick={() => void decide(card, 'request')}>
                                Request
                              </button>
                            )}
                            {card.title && (
                              <button disabled={busy} onClick={() => act(card, 'save')}>
                                <Bookmark />
                                Save
                              </button>
                            )}
                            {personal || browsing ? (
                              <button disabled={busy} onClick={() => act(card, 'skip')}>
                                <SkipForward />
                                Skip
                              </button>
                            ) : (
                              <button disabled={busy} onClick={() => act(card, 'undo')}>
                                <RotateCcw />
                                Undo skip
                              </button>
                            )}
                          </>
                        )}
                      </div>
                    )}
                  </div>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </section>
  )
}
