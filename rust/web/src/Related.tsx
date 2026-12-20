import { lazy, Suspense, useState, useEffect, useRef } from 'react'
import { DetailStrip } from './DetailStrip'
import { PosterTile } from './PosterTile'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { Api } from './api'
import type { ItemDetail } from './types'
import './related.css'
import { useStreamLinks, offers } from './StreamingBadges'

const CatalogPreview = lazy(() => import('./Discover').then((m) => ({ default: m.CatalogPreview })))

type Extra = {
  genres?: string[]
  backdropUrl?: string
  overview?: string
  rating?: number
  runtime?: number
  seasons?: number
  episodes?: number
  key: string | null
  cast: { name: string; character?: string; photo?: string }[]
}
type Title = {
  tmdbId: string
  title: string
  year: number | null
  posterUrl: string | null
  libraryId?: string
  overview?: string
  rating?: number
  inLibrary: boolean
  saved: boolean
}
type Data = { tmdbId: number | null; results: Title[] }
type Settings = { ids: number[]; region: string }
type Service = { id: number; name: string; logoUrl?: string }
type Client = { request: Api; writable: boolean }
type Video = { kind: string; id: string; title?: string | null }
export function useVideoDetails(
  { request, kind, id, title }: { request: Api } & Video,
  enabled = true
) {
  const extras = useExtras(request, kind, id, enabled)
  const links = useStreamLinks({ request, kind, id, title }, enabled)
  return { extras, links }
}

export function useExtras(request: Api | undefined, kind: string, id: string, enabled = true) {
  return useQuery({
    enabled: enabled && !!request && !!id,
    queryKey: ['video-extras', kind, id],
    queryFn: ({ signal }) =>
      request!<Extra>('for-you/extras/' + kind + '/' + id, undefined, signal),
    staleTime: 3600000,
  })
}

export function VideoDetails(props: { request: Api } & Video) {
  const { extras, links } = useVideoDetails(props)
  return (
    <div className="video-details">
      {extras.isPending && <small>Loading details…</small>}
      {extras.error && <small role="alert">{extras.error.message}</small>}
      {extras.data?.key && (
        <a
          target="_blank"
          rel="noreferrer"
          href={'https://www.youtube.com/watch?v=' + encodeURIComponent(extras.data.key)}
        >
          Watch trailer ↗
        </a>
      )}
      {!!extras.data?.cast.length && <p>{extras.data.cast.map((c) => c.name).join(' · ')}</p>}
      {links.error && <small role="alert">{links.error.message}</small>}
      {links.data && !links.data.configured && <small>Choose streaming services in Profile.</small>}
      {links.data?.configured && !links.data.links.length && (
        <small>No offers on your selected services.</small>
      )}
      {links.data?.links.map((link) => (
        <a target="_blank" rel="noreferrer" key={link.name} href={link.url}>
          {link.name} · {offers[link.offer] ?? link.offer} ↗
        </a>
      ))}
      <small>Data from TMDB · Streaming availability by JustWatch</small>
    </div>
  )
}

export default function Related({
  request,
  writable,
  item,
  section,
  admin,
}: Client & { item: ItemDetail; section: 'movies' | 'tvshows'; admin: boolean }) {
  const [selected, select] = useState<Title>()
  const ref = useRef<HTMLElement>(null)
  const [visible, setVisible] = useState(false)
  useEffect(() => {
    if (!ref.current) return
    const observer = new IntersectionObserver(([entry]) => {
      if (entry.isIntersecting) {
        setVisible(true)
        observer.disconnect()
      }
    })
    observer.observe(ref.current)
    return () => observer.disconnect()
  }, [])
  const cache = useQueryClient()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const kind = section === 'movies' ? 'movie' : 'tv'
  const path = section + '/' + item.id + '/similar'
  const query = useQuery({
    queryKey: ['similar', path],
    enabled: visible,
    queryFn: ({ signal }) => request<Data>(path, undefined, signal),
  })
  async function save(title: Title) {
    setBusy(true)
    setError('')
    try {
      await request(
        'watchlist/' + kind + '/' + title.tmdbId,
        { title: title.title, posterUrl: title.posterUrl, year: title.year },
        undefined,
        'PUT'
      )
      cache.setQueryData<Data>(
        ['similar', path],
        (old) =>
          old && {
            ...old,
            results: old.results.map((r) =>
              r.tmdbId === title.tmdbId ? { ...r, saved: true } : r
            ),
          }
      )
      await cache.invalidateQueries({ queryKey: ['recommendations'] })
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <section className="similar-panel" ref={ref}>
      {selected && (
        <Suspense fallback={<small>Opening details…</small>}>
          <CatalogPreview
            admin={admin}
            request={request}
            writable={writable}
            kind={section}
            selected={{
              title: selected.title,
              image: selected.posterUrl ?? undefined,
              year: selected.year ?? undefined,
              providerId: selected.tmdbId,
              overview: selected.overview,
              rating: selected.rating,
            }}
            close={() => select(undefined)}
            onAdded={(_, id) => {
              void cache.invalidateQueries({ queryKey: ['library'] })
              void cache.invalidateQueries({ queryKey: ['similar', path] })
              location.hash = '/' + section + '/' + id
            }}
          />
        </Suspense>
      )}
      {visible && query.isPending && <small>Finding similar titles…</small>}
      {error && <p role="alert">{error}</p>}
      {!!query.data?.results.length && (
        <DetailStrip title="Similar titles" variant="similar">
          {query.data.results.map((r) => (
            <li key={r.tmdbId}>
              <PosterTile
                request={request}
                section={section}
                id={r.tmdbId}
                title={r.title}
                year={r.year}
                poster={r.posterUrl}
                library={r.inLibrary}
                saved={r.saved}
                busy={busy}
                save={writable ? () => save(r) : undefined}
                open={() => {
                  if (r.libraryId) location.hash = '/' + section + '/' + r.libraryId
                  else select(r)
                }}
              />
            </li>
          ))}
        </DetailStrip>
      )}
    </section>
  )
}

export function Services({
  request,
  writable,
  expandedByDefault = false,
}: Client & { expandedByDefault?: boolean }) {
  const [expanded, setExpanded] = useState(expandedByDefault)
  const settings = useQuery({
    queryKey: ['streaming-settings'],
    enabled: expanded,
    queryFn: ({ signal }) => request<Settings>('user/watch-providers', undefined, signal),
  })
  return (
    <div className="service-panel">
      {!expandedByDefault && (
        <button aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
          Streaming services {expanded ? '−' : '+'}
        </button>
      )}
      {expanded && settings.error && <p role="alert">{settings.error.message}</p>}
      {expanded && settings.data && (
        <ProviderForm request={request} writable={writable} initial={settings.data} />
      )}
    </div>
  )
}
function ProviderForm({ request, writable, initial }: Client & { initial: Settings }) {
  const [region, setRegion] = useState(initial.region)
  const [chosen, setChosen] = useState(initial.ids)
  const [message, setMessage] = useState('')
  const [busy, setBusy] = useState(false)
  const cache = useQueryClient()
  const list = useQuery({
    queryKey: ['services', region],
    enabled: /^[A-Z]{2}$/.test(region),
    queryFn: ({ signal }) =>
      request<{ providers: Service[] }>(
        'settings/watch-providers?region=' + region,
        undefined,
        signal
      ),
  })
  async function save() {
    setBusy(true)
    try {
      await request('user/watch-providers', { ids: chosen, region }, undefined, 'PUT')
      cache.setQueryData(['streaming-settings'], { ids: chosen, region })
      await cache.invalidateQueries({ queryKey: ['streaming-links'] })
      await cache.invalidateQueries({ queryKey: ['streaming-providers'] })
      setMessage('Saved')
    } catch (e) {
      setMessage((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <div className="service-editor">
      <label>
        Country code
        <input
          disabled={!writable || busy}
          value={region}
          maxLength={2}
          placeholder="AT"
          onChange={(e) => {
            setRegion(e.target.value.toUpperCase())
            setChosen([])
            setMessage('')
          }}
        />
      </label>
      {list.error && <p role="alert">{list.error.message}</p>}
      {list.isFetching && <small>Loading providers…</small>}
      {list.data && (
        <div>
          {list.data.providers.map((p) => (
            <label key={p.id}>
              <input
                disabled={!writable || busy}
                type="checkbox"
                checked={chosen.includes(p.id)}
                onChange={(e) => {
                  setChosen(
                    e.target.checked ? [...chosen, p.id] : chosen.filter((id) => id !== p.id)
                  )
                  setMessage('')
                }}
              />
              {p.name}
            </label>
          ))}
        </div>
      )}
      {writable && (
        <button className="primary" disabled={!list.data || busy} onClick={save}>
          Save services
        </button>
      )}
      <small role="status">{message}</small>
    </div>
  )
}
