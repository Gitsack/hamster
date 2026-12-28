import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Activity,
  ArrowUpRight,
  Check,
  CircleDashed,
  Clock,
  Plus,
  TriangleAlert,
} from 'lucide-react'
import type { Api } from './api'
import type { Section } from './types'
import './library-status.css'

export type Status = 'available' | 'partial' | 'requested' | 'downloading' | 'missing'
export type Entry = {
  status: Status
  libraryId: string | null
  downloadId: string | null
  files: number
  total: number
}
type Defaults = { rootFolderId: string | null; qualityProfileId: string | null } | null
type Lookup = { items: Record<string, Entry>; defaults: Defaults }
export type Candidate = {
  title: string
  year?: number
  creator?: string
  creatorId?: string
  image?: string
  overview?: string
  providerId?: string
}

const labels: Record<Status, string> = {
  available: 'In library',
  partial: 'Partially available',
  requested: 'Requested',
  downloading: 'Downloading',
  missing: 'Missing',
}
const icons = {
  available: Check,
  partial: CircleDashed,
  requested: Clock,
  downloading: Activity,
  missing: TriangleAlert,
}

/** One request per result page, keyed by the provider IDs on it. */
export function useLibraryStatus(request: Api, section: Section, ids: (string | undefined)[]) {
  const keys = [...new Set(ids.filter((id): id is string => !!id))].slice(0, 100)
  const query = useQuery({
    queryKey: ['library-status', section, keys],
    enabled: keys.length > 0,
    staleTime: 30_000,
    queryFn: ({ signal }) =>
      request<Lookup>(
        'me/library/status?' + new URLSearchParams({ section, ids: keys.join(',') }),
        undefined,
        signal
      ),
  })
  return { items: query.data?.items ?? {}, defaults: query.data?.defaults ?? null }
}

/** Where a library state leads: the transfer while it runs, otherwise the entry. */
export function statusTarget(section: Section, title: string, entry?: Entry) {
  if (entry?.status === 'downloading' && entry.downloadId)
    return {
      href: '#/tools/activity?download=' + encodeURIComponent(entry.downloadId),
      label: 'View progress for ' + title,
      text: 'View progress',
      Icon: Activity,
    }
  if (entry?.libraryId)
    return {
      href: '#/' + section + '/' + entry.libraryId,
      label: 'Open ' + title,
      text: 'Open',
      Icon: ArrowUpRight,
    }
}

/** A plain statement of state, or with `link` the shortcut to the entry or transfer. */
export function StatusBadge({
  entry,
  link,
}: {
  entry?: Entry
  link?: { section: Section; title: string }
}) {
  if (!entry) return null
  const Icon = icons[entry.status]
  const detail =
    entry.status === 'partial' && entry.total > 0 ? ' · ' + entry.files + '/' + entry.total : ''
  const face = (
    <>
      <Icon aria-hidden />
      {labels[entry.status] + detail}
    </>
  )
  const target = link && statusTarget(link.section, link.title, entry)
  return target ? (
    <a
      className="library-status"
      data-status={entry.status}
      href={target.href}
      aria-label={labels[entry.status] + detail + ' · ' + target.label}
      title={labels[entry.status] + detail + ' · ' + target.text}
      onClick={(event) => event.stopPropagation()}
    >
      {face}
    </a>
  ) : (
    <span
      className="library-status"
      data-status={entry.status}
      title={labels[entry.status] + detail}
    >
      {face}
    </span>
  )
}

export function statusLabel(entry?: Entry) {
  return entry && labels[entry.status]
}

/** Adds a provider result with the admin's default folder and quality profile. */
export function useQuickAdd(
  request: Api,
  section: Section,
  defaults: Defaults,
  onAdded: (item: Candidate, id: string) => void,
  onError?: (item: Candidate, message: string) => void
) {
  const cache = useQueryClient()
  const [error, setError] = useState<{ id?: string; message: string }>()
  const mutation = useMutation({
    mutationFn: (item: Candidate) =>
      request<{ id: string }>('discovery', {
        kind: section,
        providerId: item.providerId,
        creatorId: item.creatorId,
        creator: item.creator || undefined,
        // Rust only accepts TMDB video covers.
        image:
          (section === 'movies' || section === 'tvshows') &&
          !item.image?.startsWith('https://image.tmdb.org/')
            ? undefined
            : item.image,
        overview: item.overview,
        title: item.title,
        year: item.year,
        rootFolderId: defaults?.rootFolderId,
        qualityProfileId: defaults?.qualityProfileId ?? undefined,
        fetchTracks: section === 'albums',
        entries: [],
      }),
    onMutate: () => setError(undefined),
    onSuccess: ({ id }, item) => {
      void cache.invalidateQueries({ queryKey: ['library-status', section] })
      onAdded(item, id)
    },
    onError: (e, item) => {
      setError({ id: item.providerId, message: (e as Error).message })
      onError?.(item, (e as Error).message)
    },
  })
  // Without a folder, or without the artist or author a title needs, the full dialog asks.
  const ready = (item: Candidate) =>
    !!defaults?.rootFolderId &&
    !!item.providerId &&
    (!(section === 'albums' || section === 'books') || !!item.creator)
  return { mutation, error, ready }
}

export function StatusAction({
  section,
  title,
  entry,
  add,
  busy,
  compact,
}: {
  section: Section
  title: string
  entry?: Entry
  add?: () => void
  busy?: boolean
  compact?: boolean
}) {
  const target = statusTarget(section, title, entry)
  if (target)
    return (
      <a className="status-action" href={target.href} aria-label={target.label} title={target.text}>
        <target.Icon aria-hidden />
        <span>{target.text}</span>
      </a>
    )
  if (!add) return null
  return (
    <button
      className={'status-action primary' + (compact ? ' compact' : '')}
      aria-label={'Add ' + title}
      title="Add with the default quality profile"
      disabled={busy}
      onClick={(event) => {
        event.stopPropagation()
        add()
      }}
    >
      <Plus aria-hidden />
      {!compact && <span>{busy ? 'Adding…' : 'Add'}</span>}
    </button>
  )
}
