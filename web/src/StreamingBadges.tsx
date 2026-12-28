import { useEffect, useRef, useState, type Ref } from 'react'
import { ArrowUpRight } from 'lucide-react'
import { useQuery } from '@tanstack/react-query'
import type { Api } from './api'
import './streaming.css'
import { artworkBox, artworkUrl } from './artwork'

type Provider = { id: number; name: string; logoUrl?: string; offer: string }
type Link = Provider & { url: string; direct: boolean }
type Video = { request: Api; kind: string; id: string; title?: string | null }
type Lookup = {
  id: string
  signal: AbortSignal
  resolve: (rows: Provider[]) => void
  reject: (error: unknown) => void
}

// TanStack Query deduplicates titles. Group distinct titles that appear in
// the same viewport and leave provider capacity for the active detail page.
const batches = new WeakMap<Api, Map<string, Lookup[]>>()
function enqueue({ request, kind, id }: Video, signal: AbortSignal) {
  const groups = batches.get(request) ?? new Map<string, Lookup[]>()
  batches.set(request, groups)
  return new Promise<Provider[]>((resolve, reject) => {
    const entry = { id, signal, resolve, reject }
    const pending = groups.get(kind)
    if (pending) {
      pending.push(entry)
      return
    }
    const queue = [entry]
    groups.set(kind, queue)
    window.setTimeout(async () => {
      while (queue.length) {
        const entries = queue.splice(0, 6).filter((item) => {
          if (!item.signal.aborted) return true
          item.reject(item.signal.reason)
          return false
        })
        if (!entries.length) continue
        const controller = new AbortController()
        const cancel = () => {
          if (entries.every((e) => e.signal.aborted)) controller.abort()
        }
        entries.forEach((e) => e.signal.addEventListener('abort', cancel))
        try {
          const result = await request<{ providers: Record<string, Provider[]> }>(
            'watch-providers/batch',
            { type: kind, tmdbIds: entries.map((e) => e.id) },
            controller.signal
          )
          for (const e of entries) e.resolve(result.providers[e.id] ?? [])
        } catch (error) {
          for (const e of entries) e.reject(error)
        } finally {
          entries.forEach((e) => e.signal.removeEventListener('abort', cancel))
        }
      }
      groups.delete(kind)
    }, 120)
  })
}

export function useStreamLinks({ request, kind, id, title }: Video, enabled = true) {
  return useQuery({
    enabled,
    queryKey: ['streaming-links', kind, id],
    queryFn: ({ signal }) =>
      request<{ links: Link[]; configured: boolean }>(
        'watch-providers/links?' +
          new URLSearchParams({ type: kind, tmdbId: id, title: title ?? '' }),
        undefined,
        signal
      ),
    staleTime: 900000,
  })
}

const offers: Record<string, string> = {
  flatrate: 'Subscription',
  free: 'Free',
  ads: 'With ads',
  buy: 'Buy',
  rent: 'Rent',
}

function Logo({ provider }: { provider: Provider }) {
  const [failed, setFailed] = useState(false)
  const src = artworkUrl(provider.logoUrl, 'thumb')
  return src && !failed ? (
    <img
      alt={provider.name}
      referrerPolicy="no-referrer"
      src={src}
      width={artworkBox.logo.width}
      height={artworkBox.logo.height}
      loading="lazy"
      decoding="async"
      onError={() => setFailed(true)}
      draggable={false}
    />
  ) : (
    <b title={provider.name}>{provider.name.slice(0, 2)}</b>
  )
}

export function StreamOptions({ links, target }: { links: Link[]; target?: Ref<HTMLSpanElement> }) {
  return (
    <span ref={target} className="stream-options" role="group" aria-label="Where to watch">
      {links.map((link) => {
        const offer = offers[link.offer] ?? link.offer
        const label = 'Watch on ' + link.name + ' · ' + offer
        return (
          <a
            key={link.id}
            target="_blank"
            rel="noreferrer"
            href={link.url}
            aria-label={label}
            title={link.direct ? label : link.name + ' · View on TMDB'}
          >
            <Logo provider={link} />
            <span>
              <strong>{link.name === 'Amazon Prime Video' ? 'Prime Video' : link.name}</strong>
              <small>
                {offer}
                <ArrowUpRight aria-hidden="true" />
              </small>
            </span>
          </a>
        )
      })}
    </span>
  )
}

export function StreamingBadges(props: Video & { detailed?: boolean }) {
  if (!['movie', 'tv'].includes(props.kind) || !/^[1-9]\d{0,8}$/.test(props.id)) return null
  return <VisibleOffers key={props.kind + props.id} {...props} />
}

function VisibleOffers(props: Video & { detailed?: boolean }) {
  const { kind, id, detailed } = props
  const ref = useRef<HTMLSpanElement>(null)
  const [visible, setVisible] = useState(false)
  useEffect(() => {
    const target = ref.current
    if (!target) return
    if (typeof IntersectionObserver === 'undefined') {
      setVisible(true)
      return
    }
    const observer = new IntersectionObserver(([entry]) => setVisible(entry.isIntersecting))
    observer.observe(target)
    return () => observer.disconnect()
  }, [])
  const links = useStreamLinks(props, visible && !!detailed)
  const batch = useQuery({
    enabled: visible && !detailed && !links.data,
    queryKey: ['streaming-providers', kind, id],
    queryFn: ({ signal }) => enqueue(props, signal),
    staleTime: 900000,
  })
  if (detailed) return <StreamOptions target={ref} links={links.data?.links ?? []} />
  const providers = links.data?.links ?? batch.data ?? []
  const names = providers.map((p) => p.name + ' · ' + offers[p.offer]).join(', ')
  return (
    <span ref={ref} className="stream-badges" title={names || undefined}>
      {providers.slice(0, 3).map((p) => (
        <Logo provider={p} key={p.id} />
      ))}
      {providers.length > 3 && <b>+{providers.length - 3}</b>}
    </span>
  )
}
