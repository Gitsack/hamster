import { useLayoutEffect, useRef, useState } from 'react'
import { useInfiniteQuery, useQueries, useQuery } from '@tanstack/react-query'
import { ArrowLeft, Dices, EyeOff, Shuffle, X } from 'lucide-react'
import type { ExploreSaves } from './useExploreSaves'
import type { Api } from './api'
import type { Match } from './Discover'
import { PosterTile } from './PosterTile'
import { DetailStrip } from './DetailStrip'
import { ExploreFilters, filterQuery, sortOptions } from './ExploreFilters'
import { ExploreCredits } from './ExploreCredits'
import { useSetup } from './SetupChecklist'
import { useLibraryStatus, useQuickAdd, useQuickRequest, type Candidate } from './LibraryStatus'

type Kind = 'movies' | 'tvshows'
export type Video = {
  title: string
  tmdbId: number | string
  year?: number
  posterUrl?: string
  overview?: string
  rating?: number
  genres?: string[]
  saved?: boolean
  libraryId?: string
}
type Lane = { key: string; label: string; items: Video[] }
type Page = { results: Video[]; page: number; totalPages: number; unavailable?: boolean }
type Props = {
  kind: Kind
  userId: string
  admin?: boolean
  request: Api
  choose: (items: Match[], index: number) => void
  saves: ExploreSaves
  writable: boolean
  added: Record<string, string>
  /** One-click additions; without it, tiles only show their library state. */
  onAdded?: (item: Candidate, id: string) => void
  onAddError?: (item: Candidate, message: string) => void
  /** Household members get Request, which goes through approval, instead of Add. */
  requestable?: boolean
  onRequested?: (item: Candidate) => void
}

export type Browser = Props & {
  hideLibrary: boolean
  toggleLibrary: () => void
}

const genres: Record<Kind, Record<string, number>> = {
  movies: {
    'Action': 28,
    'Comedy': 35,
    'Drama': 18,
    'Horror': 27,
    'Sci-Fi': 878,
    'Thriller': 53,
    'Romance': 10749,
    'Animation': 16,
    'Adventure': 12,
    'Crime': 80,
    'Fantasy': 14,
    'Documentary': 99,
    'Family': 10751,
    'History': 36,
    'Music': 10402,
    'Mystery': 9648,
    'TV Movie': 10770,
    'War': 10752,
    'Western': 37,
  },
  tvshows: {
    'Action': 10759,
    'Comedy': 35,
    'Drama': 18,
    'Crime': 80,
    'Sci-Fi': 10765,
    'Animation': 16,
    'Documentary': 99,
    'Mystery': 9648,
    'Reality': 10764,
    'Family': 10751,
    'Kids': 10762,
    'News': 10763,
    'Soap': 10766,
    'Talk': 10767,
    'Politics': 10768,
    'Western': 37,
  },
}
const fresh = { staleTime: 5 * 60 * 1000, refetchOnWindowFocus: false }

function unique(items: Video[]) {
  const seen = new Set<string>()
  return items.filter((item) => {
    const id = String(item.tmdbId)
    if (!item.title || !/^[1-9]\d*$/.test(id) || seen.has(id)) return false
    seen.add(id)
    return true
  })
}

function visible(context: Browser, items: Video[]) {
  return unique(items).filter(
    (v) => !context.hideLibrary || !(v.libraryId || context.added[v.tmdbId])
  )
}

function LibraryToggle({ context }: { context: Browser }) {
  return (
    <button
      className="explore-toggle"
      title="Hide library titles"
      aria-label="Hide library titles"
      aria-pressed={context.hideLibrary}
      onClick={context.toggleLibrary}
    >
      <EyeOff /> <span>Hide library titles</span>
    </button>
  )
}

export function previews({ added }: Browser, items: Video[]) {
  return items.map((video) => ({
    ...video,
    providerId: String(video.tmdbId),
    libraryId: video.libraryId || added[video.tmdbId],
    image: video.posterUrl,
  }))
}

function Surprise({ context, items }: { context: Browser; items: Video[] }) {
  const last = useRef<string | undefined>(undefined)
  return (
    <button
      className="explore-surprise"
      aria-label="Surprise me"
      title="Surprise me"
      disabled={!items.length}
      onClick={() => {
        const matches = previews(context, items)
        const choices =
          matches.length === 1
            ? matches
            : matches.filter((item) => item.providerId !== last.current)
        const picked = choices[Math.floor(Math.random() * choices.length)]
        last.current = picked.providerId
        context.choose(matches, matches.indexOf(picked))
      }}
    >
      <Dices />
      <span>Surprise me</span>
    </button>
  )
}

export function cards(context: Browser, items: Video[]) {
  return <PosterCards context={context} items={items} />
}

function PosterCards({ context, items }: { context: Browser; items: Video[] }) {
  const {
    kind,
    request,
    choose,
    writable,
    onAdded,
    onAddError,
    requestable,
    onRequested,
    saves: { mutation, isSaved },
  } = context
  const matches = previews(context, items)
  const status = useLibraryStatus(
    request,
    kind,
    matches.map((item) => item.providerId)
  )
  const ask = useQuickRequest(request, kind, onAddError, onRequested)
  const quick = useQuickAdd(
    request,
    kind,
    status.defaults,
    (item, id) => onAdded?.(item, id),
    onAddError
  )
  const tiles = matches.map((item, index) => (
    <li key={item.providerId}>
      <PosterTile
        section={kind}
        request={request}
        title={item.title}
        id={item.providerId}
        year={item.year}
        poster={item.image}
        library={!!item.libraryId}
        saved={item.saved || isSaved(item.providerId)}
        save={writable ? () => mutation.mutate(item) : undefined}
        busy={mutation.isPending}
        status={status.items[item.providerId]}
        add={
          !writable
            ? undefined
            : onAdded
              ? quick.ready(item)
                ? () => quick.mutation.mutate(item)
                : undefined
              : requestable
                ? () => ask.mutate(item)
                : undefined
        }
        adding={
          (quick.mutation.isPending && quick.mutation.variables?.providerId === item.providerId) ||
          (ask.isPending && ask.variables?.providerId === item.providerId)
        }
        verb={onAdded ? 'Add' : 'Request'}
        open={() => choose(matches, index)}
      />
    </li>
  ))
  return (
    <>
      {tiles}
      {quick.sheet}
    </>
  )
}

function row(context: Browser, lane: Lane) {
  const items = visible(context, lane.items)
  if (!items.length) return null
  return (
    <DetailStrip
      key={lane.key}
      variant="explore"
      title={lane.label}
      more={'#/tools/discover/' + context.kind + '?lane=' + encodeURIComponent(lane.key)}
    >
      {cards(context, items)}
    </DetailStrip>
  )
}

function ExploreGrid({
  context,
  title,
  lane,
  filters,
  local,
  sources,
  loading,
}: {
  context: Browser
  title: string
  lane: string
  filters?: URLSearchParams
  local?: Video[]
  sources?: string[]
  loading: boolean
}) {
  const { kind, request, userId } = context
  const base = '#/tools/discover/' + kind
  const params = new URLSearchParams(filters)
  params.set('category', lane)
  if (lane === 'genre' && !params.has('sortBy')) params.set('sortBy', 'popularity.desc')
  const feed = useInfiniteQuery({
    ...fresh,
    queryKey: ['explore', userId, kind, params.toString()],
    enabled: !local,
    initialPageParam: 1,
    queryFn: ({ signal, pageParam }) =>
      request<Page>(kind + '/discover?' + params + '&page=' + pageParam, undefined, signal),
    getNextPageParam: (page) =>
      page.page < page.totalPages && !page.unavailable ? page.page + 1 : undefined,
  })
  const all = local ?? feed.data?.pages.flatMap((page) => page.results) ?? []
  const items = visible(context, all)
  const waiting = local ? loading : feed.isFetching
  return (
    <section className="explore-page">
      <div className="explore-heading">
        <a href={base} aria-label="Back to Explore">
          <ArrowLeft />
        </a>
        <h2>{title}</h2>
        {lane === 'genre' && (
          <select
            aria-label="Sort suggestions"
            value={params.get('sortBy')!}
            onChange={(event) => {
              const updated = new URLSearchParams(location.hash.split('?')[1])
              updated.set('sortBy', event.target.value)
              location.hash = base + '?' + updated
            }}
          >
            {Object.entries(sortOptions(kind)).map(([id, label]) => (
              <option key={id} value={id}>
                {label}
              </option>
            ))}
          </select>
        )}
        {!filters && (
          <>
            <LibraryToggle context={context} />
            <Surprise context={context} items={items} />
          </>
        )}
      </div>
      {filters && (
        <ExploreFilters
          key={kind + filters.toString() + context.userId}
          genres={genres[kind]}
          context={context}
          applied={filters}
        >
          <LibraryToggle context={context} />
          <Surprise context={context} items={items} />
        </ExploreFilters>
      )}
      {!!sources?.length && <p className="explore-sources">{sources.join(' · ')}</p>}
      {items.length > 0 && <ul className="explore-grid">{cards(context, items)}</ul>}
      {!items.length && all.length > 0 && context.hideLibrary && (
        <p>All loaded titles are in your library.</p>
      )}
      {waiting ? (
        <p role="status">Loading suggestions…</p>
      ) : feed.isError || feed.data?.pages.at(-1)?.unavailable ? (
        <p>
          Suggestions unavailable.{' '}
          <button
            onClick={() => void (feed.isFetchNextPageError ? feed.fetchNextPage() : feed.refetch())}
          >
            Try again
          </button>
        </p>
      ) : feed.hasNextPage ? (
        <button className="more" onClick={() => void feed.fetchNextPage()}>
          Show more
        </button>
      ) : (
        !all.length && <p>No titles available for this selection.</p>
      )}
    </section>
  )
}

export default function Explore(props: Props) {
  const [hideLibrary, setHideLibrary] = useState(false)
  const { mutation } = props.saves
  const query = new URLSearchParams(location.hash.split('?')[1])
  const filtered = query.get('lane') === 'filtered'
  function toggleLibrary() {
    if (!filtered) return setHideLibrary(!hideLibrary)
    if (query.get('hide') === '1') query.delete('hide')
    else query.set('hide', '1')
    location.hash = location.hash.split('?')[0] + '?' + query
  }
  return (
    <>
      <Browse
        {...props}
        hideLibrary={filtered ? query.get('hide') === '1' : hideLibrary}
        toggleLibrary={toggleLibrary}
      />
      {(mutation.error || mutation.isSuccess) && (
        <div className="explore-notice">
          {mutation.error ? (
            <span role="alert">{mutation.error.message}</span>
          ) : (
            <span role="status">{mutation.variables.title} saved</span>
          )}
          <a href="#/tools/watchlist">Watchlist</a>
          <button className="icon" aria-label="Dismiss notice" onClick={() => mutation.reset()}>
            <X />
          </button>
        </div>
      )}
    </>
  )
}

// Preserve each source's ranking while giving every feed a turn. Some feeds
// return IDs as strings. Merge duplicate library and artwork data before hiding.
function blend(lists: Video[][]): Video[] {
  const sources = lists.map(unique)
  const items = new Map<string, Video>()
  const count = Math.max(0, ...sources.map((source) => source.length))
  for (let index = 0; index < count; index++) {
    for (const source of sources) {
      const item = source[index]
      if (!item) continue
      const id = String(item.tmdbId)
      const prior = items.get(id)
      items.set(
        id,
        prior
          ? {
              ...prior,
              libraryId: prior.libraryId || item.libraryId,
              saved: prior.saved || item.saved,
              overview: prior.overview || item.overview,
              posterUrl: prior.posterUrl || item.posterUrl,
              year: prior.year ?? item.year,
              rating: prior.rating ?? item.rating,
              genres: prior.genres?.length ? prior.genres : item.genres,
            }
          : item
      )
    }
  }
  return [...items.values()]
}

function Browse(context: Browser) {
  const { kind, userId, request } = context
  const setup = useSetup(request, { id: userId, isAdmin: !!context.admin })
  const movie = kind === 'movies'
  const source = movie ? 'movies' : 'tv'
  const base = '#/tools/discover/' + kind
  const params = new URLSearchParams(location.hash.split('?')[1])
  const genre = Object.entries(genres[kind]).find(([, id]) => String(id) === params.get('genreId'))
  const categories: Record<string, string> = {
    popular: movie ? 'Popular movies' : 'Popular shows',
    [movie ? 'now_playing' : 'on_the_air']: movie ? 'Now in cinemas' : 'Currently airing',
    trending: 'Trending this week',
    top_rated: 'Top rated',
    recommendations: 'Based on your recent picks',
  }
  const requested = params.get('lane') || ''
  const localSource = requested.startsWith('simkl-')
    ? 'simkl'
    : requested.startsWith('justwatch-')
      ? 'justwatch'
      : requested === 'picks' || requested === 'mix'
        ? requested
        : ''
  const lane =
    Object.hasOwn(categories, requested) ||
    ['person', 'collection', 'similar', 'filtered'].includes(requested) ||
    (requested === 'genre' && genre) ||
    localSource
      ? requested
      : ''
  const overview = useRef<HTMLDivElement>(null)
  const origin = useRef<{ href: string; top: number; left: number }>(null)
  useLayoutEffect(() => {
    const saved = origin.current
    if (!lane && saved && overview.current) {
      const link = Array.from(overview.current.querySelectorAll('a')).find(
        (a) => a.href === saved.href
      )
      const list = link?.closest('section')?.querySelector('ul')
      if (list) list.scrollLeft = saved.left
      link?.focus({ preventScroll: true })
      window.scrollTo(0, saved.top)
      origin.current = null
    } else {
      window.scrollTo(0, 0)
    }
  }, [lane, kind, genre?.[1]])
  const picks = useQuery({
    ...fresh,
    queryKey: ['recommendations', userId, 'for-you'],
    enabled: !lane || lane === 'mix' || localSource === 'picks',
    queryFn: ({ signal }) =>
      request<{ cards: (Video & { mediaType: string; externalId: string })[] }>(
        'for-you',
        undefined,
        signal
      ),
  })
  const waiting = (picks.data?.cards ?? [])
    .filter((i) => i.mediaType === (movie ? 'movie' : 'tv'))
    .map((i) => ({ ...i, tmdbId: i.externalId }))
  const external = useQueries({
    queries: ['simkl', 'justwatch'].map((service) => ({
      ...fresh,
      queryKey: ['explore', userId, kind, service],
      enabled: !lane || lane === 'mix' || localSource === service,
      queryFn: ({ signal }: { signal: AbortSignal }) =>
        request<{ lanes: Lane[] }>(
          'recommendations/' + source + '?source=' + service,
          undefined,
          signal
        ),
    })),
  })
  const keys = Object.keys(categories)
  const feeds = useQueries({
    queries: keys.map((category) => ({
      ...fresh,
      queryKey: ['explore', userId, kind, category],
      enabled: !lane || (lane === 'mix' && ['recommendations', 'trending'].includes(category)),
      queryFn: ({ signal }: { signal: AbortSignal }) =>
        request<Page>(kind + '/discover?category=' + category + '&page=1', undefined, signal),
    })),
  })
  const lanes: Lane[] = [
    { key: 'picks', label: 'For you', items: waiting },
    ...external
      .flatMap((q) => q.data?.lanes ?? [])
      .map((l) => ({ ...l, key: l.key.replace(/-(movies|shows)$/, '') })),
  ]
  const busy = [...feeds, ...external, picks].some((q) => q.isFetching)
  const rows = feeds.map((q, i) => ({
    key: keys[i],
    label: categories[keys[i]],
    items: q.data?.results ?? [],
  }))
  const sources = [
    ...lanes,
    ...rows.filter((r) => r.key === 'recommendations' || r.key === 'trending'),
  ].filter((l) => l.items.length)
  const mix = { key: 'mix', label: 'Discovery mix', items: blend(sources.map((l) => l.items)) }
  if (lane === 'person' || lane === 'collection' || lane === 'similar')
    return (
      <ExploreCredits
        key={kind + lane + params.get('id')}
        context={context}
        lane={lane}
        id={Number(params.get('id'))}
      />
    )
  if (lane) {
    const selection = lane === 'mix' ? mix : lanes.find((l) => l.key === lane)
    return (
      <ExploreGrid
        context={context}
        title={
          lane === 'genre'
            ? genre![0]
            : lane === 'filtered'
              ? 'Filtered ' + (movie ? 'movies' : 'shows')
              : categories[lane] || selection?.label || 'Explore'
        }
        lane={lane}
        filters={lane === 'genre' || lane === 'filtered' ? filterQuery(params) : undefined}
        sources={lane === 'mix' ? sources.map((source) => source.label) : undefined}
        local={localSource ? (selection?.items ?? []) : undefined}
        loading={busy}
      />
    )
  }
  const empty = ![...rows, ...lanes].some((l) => l.items.length)
  const filtered = !empty && ![...rows, ...lanes].some((l) => visible(context, l.items).length)
  return (
    <div
      className="explore"
      ref={overview}
      onClickCapture={(event) => {
        const a = (event.target as Element).closest('a')
        if (
          !a ||
          !a.hash.startsWith(base + '?lane=') ||
          event.metaKey ||
          event.ctrlKey ||
          event.shiftKey
        )
          return
        origin.current = {
          href: a.href,
          top: window.scrollY,
          left: a.closest('section')?.querySelector('ul')?.scrollLeft ?? 0,
        }
      }}
    >
      <ExploreFilters key={kind + userId} genres={genres[kind]} context={context}>
        {sources.length > 1 && (
          <a
            className="explore-mix"
            href={base + '?lane=mix'}
            aria-label="Discovery mix"
            title="Discovery mix"
          >
            <Shuffle />
            <span>Discovery mix</span>
          </a>
        )}
        <LibraryToggle context={context} />
        <Surprise
          context={context}
          items={visible(context, [...mix.items, ...rows.flatMap((r) => r.items)])}
        />
      </ExploreFilters>
      <DetailStrip title="Genres" variant="genres">
        {Object.entries(genres[kind]).map(([name, id]) => (
          <li key={id}>
            <a href={base + '?lane=genre&genreId=' + id}>{name}</a>
          </li>
        ))}
      </DetailStrip>
      {row(context, lanes[0])}
      {rows.map((l, i) =>
        feeds[i].isLoading && l.key !== 'recommendations' ? (
          <section key={l.key} className="explore-loading" aria-label={'Loading ' + l.label}>
            <h2>{l.label}</h2>
            <div />
          </section>
        ) : (
          row(context, l)
        )
      )}
      {lanes.slice(1).map((l) => row(context, l))}
      {!busy && filtered && (
        <p>
          All suggestions are in your library.{' '}
          <button onClick={context.toggleLibrary}>Show all titles</button>
        </p>
      )}
      {!busy && empty && setup.missing('metadata') && (
        <div className="empty">
          <p>Popular, trending and upcoming titles come from TMDB once it has an API key.</p>
          <a className="empty-action" href="#/tools/media">
            Add a TMDB API key
          </a>
        </div>
      )}
      {!busy && empty && !setup.missing('metadata') && (
        <p>
          No suggestions available. Try searching by title.{' '}
          <button
            onClick={() => {
              for (const q of [...feeds, ...external, picks]) void q.refetch()
            }}
          >
            Try again
          </button>
        </p>
      )}
    </div>
  )
}
