import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Activity,
  ArrowUpRight,
  Check,
  CircleDashed,
  Clock,
  Plus,
  Send,
  TriangleAlert,
  X,
} from 'lucide-react'
import type { Api } from './api'
import type { Section } from './types'
import {
  askedLabels,
  mediaTypes,
  openRequest,
  statusLabel,
  type Entry,
  type RequestSection,
} from './requestState'
import { useLeftover } from './useLeftover'
import './library-status.css'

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
  genres?: string[]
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
  return {
    items: query.data?.items ?? {},
    defaults: query.data?.defaults ?? null,
    checking: query.isLoading,
  }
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
  if (entry?.request)
    return {
      href: '#/requests',
      label: 'View your request for ' + title,
      text: 'View request',
      Icon: Send,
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
  const label = statusLabel(entry)!
  const declined = label === askedLabels.declined
  const Icon = declined ? X : icons[entry.status]
  const status = declined ? 'declined' : entry.status
  const detail =
    entry.status === 'partial' && entry.total > 0 ? ' · ' + entry.files + '/' + entry.total : ''
  const face = (
    <>
      <Icon aria-hidden />
      {label + detail}
    </>
  )
  const target = link && statusTarget(link.section, link.title, entry)
  return target ? (
    <a
      className="library-status"
      data-status={status}
      href={target.href}
      aria-label={label + detail + ' · ' + target.label}
      title={label + detail + ' · ' + target.text}
      onClick={(event) => event.stopPropagation()}
    >
      {face}
    </a>
  ) : (
    <span
      className="library-status"
      data-status={status}
      title={label + detail}
    >
      {face}
    </span>
  )
}

/** The member's open request, shown beside the badge when some files are already here. */
export function RequestBadge({ entry }: { entry?: Entry }) {
  const asked = openRequest(entry)
  if (!asked) return null
  const Icon = asked === 'declined' ? X : asked === 'approved' ? Check : Clock
  return (
    <span className="library-status" data-status={asked === 'declined' ? asked : 'requested'}>
      <Icon aria-hidden />
      {askedLabels[asked]}
    </span>
  )
}

/**
 * Adds a provider result with the admin's default folder and quality profile. That also
 * makes it wanted, so render `sheet`: it asks about files an undo left behind.
 */
export function useQuickAdd(
  request: Api,
  section: Section,
  defaults: Defaults,
  onAdded: (item: Candidate, id: string) => void,
  onError?: (item: Candidate, message: string) => void
) {
  const cache = useQueryClient()
  const [error, setError] = useState<{ id?: string; message: string }>()
  const leftover = useLeftover(request, 'add')
  const video = section === 'movies' || section === 'tvshows'
  const mutation = useMutation({
    mutationFn: async (item: Candidate) => {
      if (
        video &&
        !(await leftover.confirm({
          kind: mediaTypes[section],
          id: item.providerId,
          title: item.title,
        }))
      )
        return
      return request<{ id: string }>('discovery', {
        kind: section,
        providerId: item.providerId,
        creatorId: item.creatorId,
        creator: item.creator || undefined,
        // Rust only accepts TMDB video covers.
        image:
          video &&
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
      })
    },
    onMutate: () => setError(undefined),
    onSuccess: (reply, item) => {
      if (!reply) return
      void cache.invalidateQueries({ queryKey: ['library-status', section] })
      onAdded(item, reply.id)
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
  return { mutation, error, ready, sheet: leftover.sheet }
}

/**
 * Household members ask through the normal approval flow: save the title to their
 * watchlist, then move it to their requests. Admins see it under pending requests.
 */
export function useQuickRequest(
  request: Api,
  section: RequestSection,
  onError?: (item: Candidate, message: string) => void,
  onRequested?: (item: Candidate) => void
) {
  const cache = useQueryClient()
  const media = mediaTypes[section]
  return useMutation({
    mutationFn: async (item: Candidate) => {
      const target = media + '/' + encodeURIComponent(item.providerId!)
      let saved: unknown
      try {
        await request(
          'watchlist/' + target,
          {
            title: Array.from(item.title).slice(0, 255).join(''),
            year: item.year,
            posterUrl: item.image && item.image.length <= 512 ? item.image : null,
            genres: item.genres?.slice(0, 20).map((g) => Array.from(g).slice(0, 64).join('')) ?? [],
          },
          undefined,
          'PUT'
        )
      } catch (error) {
        // Already saved is fine. Anything else surfaces if the request below fails too.
        saved = error
      }
      try {
        // A one-click request for a show covers all regular seasons.
        await request(
          'me/requests/' + target,
          section === 'tvshows' ? { season: -1 } : {},
          undefined,
          'PUT'
        )
      } catch (error) {
        throw saved ?? error
      }
    },
    // After a failure too: another tab may already have asked for this title.
    onSettled: () => void cache.invalidateQueries({ queryKey: ['library-status', section] }),
    onSuccess: (_, item) => {
      onRequested?.(item)
      for (const queryKey of [['explore'], ['recommendations'], ['similar']])
        void cache.invalidateQueries({ queryKey, refetchType: 'none' })
    },
    onError: (e, item) => onError?.(item, (e as Error).message),
  })
}

export function StatusAction({
  section,
  title,
  entry,
  add,
  busy,
  busyLabel,
  compact,
  verb = 'Add',
}: {
  section: Section
  title: string
  entry?: Entry
  add?: () => void
  busy?: boolean
  busyLabel?: string
  compact?: boolean
  /** Request for household members, who go through approval. */
  verb?: 'Add' | 'Request'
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
      aria-label={verb + ' ' + title}
      title={
        verb === 'Add'
          ? 'Add with the default quality profile'
          : section === 'tvshows'
            ? 'Ask an administrator to add all regular seasons'
            : 'Ask an administrator to add this'
      }
      disabled={busy}
      onClick={(event) => {
        event.stopPropagation()
        add()
      }}
    >
      {verb === 'Add' ? <Plus aria-hidden /> : <Send aria-hidden />}
      {!compact && <span>{busy ? (busyLabel ?? (verb === 'Add' ? 'Adding…' : 'Requesting…')) : verb}</span>}
    </button>
  )
}
