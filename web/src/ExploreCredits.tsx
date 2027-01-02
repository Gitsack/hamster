import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { ArrowLeft } from 'lucide-react'
import { cards, type Browser, type Video } from './Explore'
import { CatalogCover } from './CatalogCover'

type Credits = {
  name?: string
  art?: string
  description?: string
  truncated?: boolean
  results: (Video & { hasFile?: boolean })[]
}
export function ExploreCredits({
  context,
  lane,
  id,
}: {
  context: Browser
  lane: string
  id: number
}) {
  const { request, kind, userId } = context
  const collection = lane === 'collection'
  const [missing, toggle] = useState(false)
  const [more, setMore] = useState(false)
  const similar = lane === 'similar'
  const path = similar
    ? kind + '/similar?tmdbId=' + id
    : 'explore/' + lane + '/' + (kind === 'movies' ? 'movie' : 'tv') + '/' + id
  const valid = Number.isInteger(id) && id > 0 && id < 1e9
  const { data, isLoading, error, refetch } = useQuery({
    enabled: valid,
    queryKey: ['explore', userId, kind, path],
    queryFn: ({ signal }) => request<Credits>(path, undefined, signal),
    staleTime: 60000,
  })
  const items = data?.results ?? []
  const owned = items.filter((i) => i.hasFile).length
  const visible = missing ? items.filter((i) => !i.hasFile) : items
  const base = '#/tools/discover/' + kind
  return (
    <section className="explore-page credits-page">
      <div className="explore-heading">
        <a href={base} aria-label="Back to Explore">
          <ArrowLeft />
        </a>
        <h2>
          {data?.name || (similar ? 'Similar titles' : collection ? 'Collection' : 'Filmography')}
        </h2>
      </div>
      {isLoading ? (
        <p role="status">Finding titles…</p>
      ) : error || !valid ? (
        <p role="alert">
          Couldn’t load titles. {valid && <button onClick={() => void refetch()}>Retry</button>}
        </p>
      ) : (
        <>
          {!similar && (
            <div className="credits-about">
              {data?.art && <CatalogCover section={kind} src={data.art} />}
              <div>
                {lane === 'person' && (
                  <nav aria-label="Filmography" className="section-tabs">
                    {['movies', 'tvshows'].map((k) => (
                      <a
                        key={k}
                        href={'#/tools/discover/' + k + '?lane=person&id=' + id}
                        aria-current={k === kind ? 'page' : undefined}
                      >
                        {k === 'movies' ? 'Movies' : 'TV shows'}
                      </a>
                    ))}
                  </nav>
                )}
                {data?.description && (
                  <p>
                    {data.description.length > 220 && !more
                      ? data.description.slice(0, 218).trimEnd() + '…'
                      : data.description}{' '}
                    {data.description.length > 220 && (
                      <button onClick={() => setMore(!more)}>{more ? 'Less' : 'More'}</button>
                    )}
                  </p>
                )}
              </div>
            </div>
          )}
          {items.length > 0 && (
            <div className="credits-count">
              {collection && <progress value={owned} max={items.length} />}
              <span>
                {owned} of {items.length} on disk
              </span>
              <button aria-pressed={missing} onClick={() => toggle(!missing)}>
                {kind === 'movies' ? 'Not on disk' : 'Missing only'}
              </button>
            </div>
          )}
          {visible.length ? (
            <ul className="explore-grid">{cards(context, visible)}</ul>
          ) : (
            <p>{missing ? 'All listed titles are on disk.' : 'No titles found.'}</p>
          )}
          {data?.truncated && <p>Showing up to 120 titles.</p>}
        </>
      )}
    </section>
  )
}
