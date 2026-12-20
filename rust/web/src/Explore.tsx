import { useLayoutEffect } from 'react'
import { useInfiniteQuery, useQueries, useQuery } from '@tanstack/react-query'
import { ArrowLeft } from 'lucide-react'
import type { Api } from './api'
import type { Match } from './Discover'
import { PosterTile } from './PosterTile'
import { DetailStrip } from './DetailStrip'

type Kind = 'movies' | 'tvshows'
type Video = {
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
  request: Api
  choose: (item: Match) => void
  added: Record<string, string>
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

function Tile({ video, context }: { video: Video; context: Props }) {
  const { kind, request, added, choose } = context
  const id = String(video.tmdbId)
  const libraryId = video.libraryId || added[id]
  return (
    <PosterTile
      section={kind}
      request={request}
      title={video.title}
      id={id}
      year={video.year}
      poster={video.posterUrl}
      library={!!libraryId}
      saved={video.saved}
      open={() =>
        choose({
          title: video.title,
          providerId: id,
          libraryId,
          year: video.year,
          image: video.posterUrl,
          overview: video.overview,
          rating: video.rating,
          genres: video.genres,
        })
      }
    />
  )
}

function cards(context: Props, items: Video[]) {
  return items.map((video) => (
    <li key={video.tmdbId}>
      <Tile context={context} video={video} />
    </li>
  ))
}

function row(context: Props, lane: Lane) {
  const items = unique(lane.items)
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
  genre,
  sort,
  local,
  loading,
}: {
  context: Props
  title: string
  lane: string
  genre?: number
  sort: string
  local?: Video[]
  loading: boolean
}) {
  const { kind, request, userId } = context
  const base = '#/tools/discover/' + kind
  const params = new URLSearchParams({ category: lane })
  if (genre) {
    params.set('genreId', String(genre))
    params.set('sortBy', sort)
  }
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
  const items = unique(local ?? feed.data?.pages.flatMap((page) => page.results) ?? [])
  const waiting = local ? loading : feed.isFetching
  return (
    <section className="explore-page">
      <div className="explore-heading">
        <a href={base} aria-label="Back to Explore">
          <ArrowLeft />
        </a>
        <h2>{title}</h2>
        {genre && (
          <select
            aria-label="Sort suggestions"
            value={sort}
            onChange={(e) => {
              location.hash = base + '?lane=genre&genreId=' + genre + '&sortBy=' + e.target.value
            }}
          >
            <option value="popularity.desc">Popular</option>
            <option value={kind === 'movies' ? 'primary_release_date.desc' : 'first_air_date.desc'}>
              Newest
            </option>
            <option value="vote_average.desc">Top rated</option>
            {kind === 'movies' && <option value="revenue.desc">Revenue</option>}
          </select>
        )}
      </div>
      {items.length > 0 && <ul className="explore-grid">{cards(context, items)}</ul>}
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
        !items.length && <p>No titles available for this selection.</p>
      )}
    </section>
  )
}

export default function Explore(context: Props) {
  const { kind, userId, request } = context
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
      : requested === 'picks'
        ? 'picks'
        : ''
  const lane =
    Object.hasOwn(categories, requested) || (requested === 'genre' && genre) || localSource
      ? requested
      : ''
  useLayoutEffect(() => {
    window.scrollTo(0, 0)
  }, [lane, kind, genre?.[1]])
  const picks = useQuery({
    ...fresh,
    queryKey: ['recommendations', userId, 'for-you'],
    enabled: !lane || localSource === 'picks',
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
      enabled: !lane || localSource === service,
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
      enabled: !lane,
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
  if (lane) {
    const selection = lanes.find((l) => l.key === lane)
    return (
      <ExploreGrid
        context={context}
        title={lane === 'genre' ? genre![0] : categories[lane] || selection?.label || 'Explore'}
        lane={lane}
        genre={lane === 'genre' ? genre?.[1] : undefined}
        sort={params.get('sortBy') || 'popularity.desc'}
        local={localSource ? (selection?.items ?? []) : undefined}
        loading={picks.isFetching || external.some((q) => q.isFetching)}
      />
    )
  }
  const busy = [...feeds, ...external, picks].some((q) => q.isFetching)
  const rows = feeds.map((q, i) => ({
    key: keys[i],
    label: categories[keys[i]],
    items: q.data?.results ?? [],
  }))
  const empty = ![...rows, ...lanes].some((l) => l.items.length)
  return (
    <div className="explore">
      <DetailStrip title="Browse by genre" variant="genres">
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
      {!busy && empty && (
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
