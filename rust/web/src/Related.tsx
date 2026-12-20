import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { Api } from './api'
import type { Section, ItemDetail } from './types'
import './related.css'

type Link = { logoUrl?: string; name: string; url: string; offer: string }
type Extra = { key: string | null; cast: { name: string; character?: string; photo?: string }[] }
type Title = {
  tmdbId: string
  title: string
  year: number | null
  posterUrl: string | null
  inLibrary: boolean
  saved: boolean
}
type Data = { tmdbId: number | null; results: Title[] }
type Settings = { ids: number[]; region: string }
type Service = { id: number; name: string }
type Client = { request: Api; writable: boolean }
type Video = { kind: string; id: string; title?: string | null }
const offers: Record<string, string> = {
  flatrate: 'Subscription',
  free: 'Free',
  ads: 'With ads',
  buy: 'Buy',
  rent: 'Rent',
}

export function useVideoDetails(
  { request, kind, id, title }: { request: Api } & Video,
  enabled = true
) {
  const extras = useQuery({
    enabled,
    queryKey: ['video-extras', kind, id],
    queryFn: ({ signal }) => request<Extra>('for-you/extras/' + kind + '/' + id, undefined, signal),
    staleTime: 3600000,
  })
  const links = useQuery({
    enabled,
    queryKey: ['streaming-links', kind, id, title],
    queryFn: ({ signal }) =>
      request<{ links: Link[]; configured: boolean }>(
        'watch-providers/links?type=' +
          kind +
          '&tmdbId=' +
          id +
          '&title=' +
          encodeURIComponent(title ?? ''),
        undefined,
        signal
      ),
  })
  return { extras, links }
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
      {links.data && !links.data.configured && <small>Choose streaming services in For you.</small>}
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
}: Client & { item: ItemDetail; section: Section }) {
  const [expanded, setExpanded] = useState(false)
  const cache = useQueryClient()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const supported = section === 'movies' || section === 'tvshows'
  const kind = section === 'movies' ? 'movie' : 'tv'
  const path = section + '/' + item.id + '/similar'
  const query = useQuery({
    queryKey: ['similar', path],
    enabled: supported && expanded,
    queryFn: ({ signal }) => request<Data>(path, undefined, signal),
  })
  if (!supported) return null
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
    <div className="similar-panel">
      <button aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
        Similar titles &amp; streaming {expanded ? '−' : '+'}
      </button>
      {expanded && (
        <>
          {query.isPending && <small>Checking TMDB…</small>}
          {(query.error || error) && <p role="alert">{query.error?.message || error}</p>}
          {query.data && !query.data.tmdbId && (
            <small>Link this title to TMDB to see related titles.</small>
          )}
          {query.data?.tmdbId && (
            <VideoDetails
              request={request}
              kind={kind}
              id={String(query.data.tmdbId)}
              title={item.title}
            />
          )}
          {query.data?.results.map((r) => (
            <div key={r.tmdbId} className="similar-entry">
              <a
                target="_blank"
                rel="noreferrer"
                href={'https://www.themoviedb.org/' + kind + '/' + r.tmdbId}
              >
                {r.title} {r.year ?? ''}
              </a>
              {r.inLibrary ? (
                <small>In library</small>
              ) : r.saved ? (
                <small>Saved</small>
              ) : (
                writable && (
                  <button disabled={busy} onClick={() => save(r)}>
                    Save
                  </button>
                )
              )}
            </div>
          ))}
        </>
      )}
    </div>
  )
}

export function Services({ request, writable }: Client) {
  const [expanded, setExpanded] = useState(false)
  const settings = useQuery({
    queryKey: ['streaming-settings'],
    enabled: expanded,
    queryFn: ({ signal }) => request<Settings>('user/watch-providers', undefined, signal),
  })
  return (
    <div className="service-panel">
      <button aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
        Streaming services {expanded ? '−' : '+'}
      </button>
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
