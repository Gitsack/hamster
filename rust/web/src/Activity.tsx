import { useEffect, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import {
  RefreshCw,
  Pause,
  Play,
  X,
  Inbox,
  FolderSearch,
  Disc3,
  BookOpen,
  Download,
  Film,
  Tv,
} from 'lucide-react'
import type { Api } from './api'
import type { User } from './types'
import './activity.css'

type Props = { user: User; request: Api; writable: boolean }
type Counts = {
  active: number
  failed: number
  failedRoutine: number
  archived: number
  importing: number
  stuckImporting: number
  unmatchedPending: number
}
type Entry = {
  id: string
  title?: string
  status?: string
  downloadClient?: string
  clientType?: string
  progress?: number
  eta?: number
  size?: string
  remaining?: string
  stuck?: boolean
  severity?: string
  errorMessage?: string
  sourceTitle?: string
  eventType?: string
  coverUrl?: string
  quality?: string
  data?: { error?: string; indexer?: string; filesImported?: number }
  media?: {
    movieTitle?: string
    albumTitle?: string
    tvShowTitle?: string
    bookTitle?: string
    movieId?: string
    tvShowId?: string
    albumId?: string
    bookId?: string
    seasonNumber?: number
    episodeNumber?: number
    episodeTitle?: string
  }
  createdAt?: string
  completedAt?: string
  updatedAt?: string
}
type Page = { data: Entry[]; meta?: { lastPage: number; currentPage: number; total: number } }
type Tab = 'Queue' | 'Importing' | 'Failed' | 'Completed' | 'History'
const tabs: Tab[] = ['Queue', 'Importing', 'Failed', 'Completed', 'History']
const commands = ['sabnzbd', 'nzbget', 'transmission', 'qbittorrent', 'deluge']

const eventFilters = [
  { id: 'all', label: 'All events', events: '' },
  { id: 'grabbed', label: 'Grabbed', events: 'grabbed' },
  { id: 'downloaded', label: 'Downloaded', events: 'download_completed' },
  { id: 'imported', label: 'Imported', events: 'import_completed' },
  { id: 'failures', label: 'Failures', events: 'download_failed,import_failed' },
  { id: 'deleted', label: 'Deleted', events: 'deleted' },
  { id: 'renamed', label: 'Renamed', events: 'renamed' },
]
const activityPath = '#/tools/activity'
const historyPath = activityPath + '/history'
const queueViews = ['Queue', 'Importing', 'Failed', 'Completed'] as const
function queueHref(view: (typeof queueViews)[number]) {
  return view === 'Queue' ? activityPath : activityPath + '/' + view.toLowerCase()
}

export function ActivityNavigation({
  user,
  tab,
  counts,
}: {
  user: User
  tab: 'Queue' | 'Imports' | 'History'
  counts?: Counts
}) {
  const review = location.hash.startsWith('#/tools/review')
  const alert = counts && counts.failed + counts.stuckImporting
  const queue = counts && counts.active + counts.importing + counts.failed
  return (
    <>
      <nav className="section-tabs activity-nav" aria-label="Activity">
        <a href={activityPath} aria-current={tab === 'Queue' ? 'page' : undefined}>
          Queue
          {!!queue && <span data-alert={!!alert}>{queue}</span>}
        </a>
        {user.isAdmin && (
          <a href="#/tools/imports" aria-current={tab === 'Imports' ? 'page' : undefined}>
            Imports
            {!!counts?.unmatchedPending && <span>{counts.unmatchedPending}</span>}
          </a>
        )}
        <a href={historyPath} aria-current={tab === 'History' ? 'page' : undefined}>
          History
        </a>
      </nav>
      {tab === 'Imports' && user.isAdmin && (
        <nav className="subtabs activity-switch" aria-label="Import tools">
          <a href="#/tools/imports" aria-current={!review ? 'page' : undefined}>
            Import files
          </a>
          <a href="#/tools/review" aria-current={review ? 'page' : undefined}>
            Review
          </a>
        </nav>
      )}
    </>
  )
}

function mediaTarget(media: Entry['media']) {
  if (media?.tvShowId) {
    const code =
      media.seasonNumber != null && media.episodeNumber != null
        ? 'S' +
          String(media.seasonNumber).padStart(2, '0') +
          'E' +
          String(media.episodeNumber).padStart(2, '0')
        : null
    return {
      href: '#/tvshows/' + media.tvShowId,
      title: [media.tvShowTitle, code, media.episodeTitle].filter(Boolean).join(' · '),
      icon: Tv,
    }
  }
  if (media?.movieId)
    return { href: '#/movies/' + media.movieId, title: media.movieTitle, icon: Film }
  if (media?.bookId)
    return { href: '#/books/' + media.bookId, title: media.bookTitle, icon: BookOpen }
  if (media?.albumId)
    return { href: '#/albums/' + media.albumId, title: media.albumTitle, icon: Disc3 }
}

function ActivityArt({ row }: { row: Entry }) {
  const [failed, setFailed] = useState(false)
  const Icon = mediaTarget(row.media)?.icon ?? Download
  return (
    <div className="activity-art" data-square={!!row.media?.albumId} aria-hidden="true">
      {row.coverUrl && !failed ? (
        <img
          src={row.coverUrl}
          loading="lazy"
          referrerPolicy="no-referrer"
          alt=""
          onError={() => setFailed(true)}
          onLoad={(e) => {
            if (e.currentTarget.naturalWidth <= 2) setFailed(true)
          }}
        />
      ) : (
        <Icon />
      )}
    </div>
  )
}

function eta(s?: number) {
  if (!s || s < 0) return null
  if (s < 60) return s + 's'
  if (s < 3600) return Math.floor(s / 60) + 'm'
  return Math.floor(s / 3600) + 'h ' + Math.floor((s % 3600) / 60) + 'm'
}

const eventLabels: Record<string, string> = {
  download_completed: 'Downloaded',
  download_failed: 'Download failed',
  import_completed: 'Imported',
  import_failed: 'Import failed',
}
function historyDetail(row: Entry) {
  const data = row.data
  if (row.eventType === 'grabbed' && typeof data?.indexer === 'string') return data.indexer
  if (row.eventType === 'import_completed' && typeof data?.filesImported === 'number')
    return data.filesImported + (data.filesImported === 1 ? ' file' : ' files')
}

function size(value?: string) {
  if (value == null) return ''
  const n = Number(value)
  if (n < 1024) return n + ' B'
  if (n < 1024 ** 2) return Math.round(n / 1024) + ' KB'
  return n >= 1024 ** 3 ? (n / 1024 ** 3).toFixed(2) + ' GB' : (n / 1024 ** 2).toFixed(1) + ' MB'
}
function path(tab: Tab, page: number, severity: string) {
  if (tab === 'Queue') return 'queue'
  const base = tab === 'History' ? 'history?' : 'queue/history?status=' + tab.toLowerCase() + '&'
  return base + 'limit=40&page=' + page + (tab === 'Failed' ? '&severity=' + severity : '')
}
function date(value?: string) {
  return value
    ? new Date(value).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })
    : ''
}
export default function Activity({ request, writable, user }: Props) {
  const [route, params] = location.hash.split('?')
  const tab = tabs.find((tab) => route.endsWith('/' + tab.toLowerCase())) ?? 'Queue'
  const query = new URLSearchParams(params)
  const filter = eventFilters.find((f) => f.id === query.get('event')) ?? eventFilters[0]
  const severity =
    ['all', 'attention', 'routine', 'archived'].find((s) => s === query.get('severity')) ?? 'all'
  const page = Math.max(1, Math.min(100000, Number.parseInt(query.get('page') ?? '', 10) || 1))
  const setPage = (next: number) => {
    query.set('page', String(next))
    location.hash = route + '?' + query.toString()
  }
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  useEffect(() => setNotice(''), [route])
  const manage = writable && user.isAdmin
  const counts = useQuery({
    queryKey: ['activityCounts', user.id],
    queryFn: ({ signal }) => request<Counts>('activity/counts', undefined, signal),
    refetchInterval: 15000,
  })
  const summary = useQuery({
    enabled: tab === 'History',
    queryKey: ['activity-summary', user.id],
    queryFn: ({ signal }) =>
      request<{ summary: Record<string, number> }>('history/summary?days=7', undefined, signal),
  })
  const failures =
    (summary.data?.summary.download_failed ?? 0) + (summary.data?.summary.import_failed ?? 0)
  const url =
    path(tab, page, severity) +
    (tab === 'History' && filter.events ? '&eventType=' + filter.events : '')
  const rows = useQuery({
    queryKey: ['activity', user.id, url],
    queryFn: async ({ signal }): Promise<Page> => {
      const data = await request<Entry[] | Page>(url, undefined, signal)
      return Array.isArray(data) ? { data } : data
    },
    refetchInterval: tab === 'Queue' || tab === 'Importing' ? 10000 : false,
  })
  const meta = rows.data?.meta
  useEffect(() => {
    if (meta && meta.lastPage < page) setPage(Math.max(meta.lastPage, 1))
  }, [meta, page])
  const stats = counts.data
  const badges = stats
    ? {
        Queue: stats.active,
        Importing: stats.importing,
        Failed: stats.failed + stats.failedRoutine,
        Completed: undefined,
        History: undefined,
      }
    : null
  async function change(endpoint?: string, method = 'POST', body?: object) {
    setBusy(true)
    setNotice('')
    try {
      if (endpoint) await request(endpoint, body, undefined, method)
    } catch (e) {
      setNotice(e instanceof Error ? e.message : 'Could not update the queue.')
    } finally {
      await Promise.all([rows.refetch(), counts.refetch(), tab === 'History' && summary.refetch()])
      setBusy(false)
    }
  }
  return (
    <section className="activity-panel">
      <ActivityNavigation
        tab={tab === 'History' ? 'History' : 'Queue'}
        user={user}
        counts={stats}
      />
      <div className="activity-controls">
        {tab === 'History' ? (
          <div className="activity-filter">
            <select
              aria-label="Filter events"
              value={filter.id}
              onChange={(e) => (location.hash = historyPath + '?event=' + e.target.value)}
            >
              {eventFilters.map((f) => (
                <option key={f.id} value={f.id}>
                  {f.label}
                </option>
              ))}
            </select>
            {summary.data && (
              <span>
                Last 7 days · <b>{summary.data.summary.grabbed ?? 0}</b> grabbed ·{' '}
                <b>{summary.data.summary.import_completed ?? 0}</b> imported ·{' '}
                <a href={historyPath + '?event=failures'} data-alert={!!failures}>
                  {failures} failed
                </a>
              </span>
            )}
          </div>
        ) : (
          <nav className="subtabs activity-switch" aria-label="Queue view">
            {queueViews.map((view) => (
              <a key={view} href={queueHref(view)} aria-current={tab === view ? 'page' : undefined}>
                {view === 'Queue' ? 'Active' : view}
                {!!badges?.[view] && (
                  <span data-alert={view === 'Failed' && !!stats?.failed}>{badges[view]}</span>
                )}
              </a>
            ))}
          </nav>
        )}
        <button
          disabled={busy}
          onClick={() => change(manage && tab !== 'History' ? 'queue/refresh' : undefined)}
        >
          <RefreshCw />
          {manage && tab !== 'History' ? 'Sync clients' : 'Refresh'}
        </button>
      </div>
      {user.isAdmin && !!stats?.unmatchedPending && tab === 'Queue' && (
        <a className="activity-warning" href="#/tools/review">
          <FolderSearch />
          {stats.unmatchedPending} unmatched {stats.unmatchedPending === 1 ? 'file' : 'files'} to
          review
        </a>
      )}
      {stats && stats.stuckImporting > 0 && (tab === 'Queue' || tab === 'Importing') && (
        <p className="activity-warning">
          {stats.stuckImporting} {stats.stuckImporting === 1 ? 'import has' : 'imports have'} had no
          updates for ten minutes.
        </p>
      )}
      {tab === 'Queue' && user.isAdmin && (
        <Maintenance
          request={request}
          writable={writable}
          reload={() => change()}
          disabled={busy}
        />
      )}
      {tab === 'Failed' && (
        <div className="activity-controls">
          <label>
            Failure type{' '}
            <select
              value={severity}
              onChange={(e) => (location.hash = route + '?severity=' + e.target.value)}
            >
              <option value="all">All failures</option>
              <option value="attention">Needs attention</option>
              <option value="routine">Routine</option>
              <option value="archived">Archived ({stats?.archived ?? 0})</option>
            </select>
          </label>
          {manage && !!rows.data?.data.length && (
            <button
              disabled={busy}
              onClick={() => {
                const ids = rows.data.data.map((r) => r.id)
                const restore = severity === 'archived'
                if (
                  confirm(
                    (restore ? 'Restore ' : 'Archive ') +
                      ids.length +
                      ' failures on this page? No files will change.'
                  )
                ) {
                  void change(
                    'queue/clear-failed?severity=' + (restore ? 'all' : severity),
                    'POST',
                    { ids, restore }
                  )
                }
              }}
            >
              {severity === 'archived' ? 'Restore page' : 'Archive page'}
            </button>
          )}
        </div>
      )}
      {tab === 'History' && summary.error && (
        <p role="alert">Couldn’t load the seven-day summary.</p>
      )}
      {(notice || rows.error || counts.error) && (
        <p role="alert">{notice || rows.error?.message || counts.error?.message}</p>
      )}
      {rows.isPending && <p role="status">Loading activity…</p>}
      {rows.data && !rows.data.data.length && (
        <div className="activity-clear">
          <Inbox />
          {tab === 'Queue'
            ? 'No active downloads'
            : tab === 'History'
              ? filter.id === 'all'
                ? 'No events yet'
                : 'No matching events'
              : 'No ' + tab.toLowerCase() + ' downloads'}
        </div>
      )}
      {rows.data?.data.map((row) => {
        const active = tab === 'Queue'
        const paused = row.status === 'paused'
        const canChange = active && manage && row.clientType && commands.includes(row.clientType)
        const target = mediaTarget(row.media)
        const source = row.title || row.sourceTitle
        const title = target?.title || source || 'Library event'
        const status = row.eventType || row.status || ''
        const label = row.stuck
          ? 'Needs attention'
          : (eventLabels[status] ?? status.replaceAll('_', ' '))
        const pct = Math.min(100, Math.max(0, Number(row.progress) || 0))
        const alert = row.severity === 'error' || row.stuck || status.endsWith('_failed')
        const failure =
          row.errorMessage || (alert && typeof row.data?.error === 'string' ? row.data.error : null)
        const metadata = [
          row.downloadClient,
          row.quality,
          historyDetail(row),
          size(row.size),
          active && row.remaining != null ? size(row.remaining) + ' left' : null,
          active && !paused && eta(row.eta),
          !active && date(row.completedAt || row.updatedAt || row.createdAt),
        ]
          .filter(Boolean)
          .join(' · ')
        return (
          <article className="activity-row activity-transfer" key={row.id}>
            <ActivityArt row={row} />
            <div className="activity-main">
              <strong>{target?.title ? <a href={target.href}>{title}</a> : title}</strong>
              {metadata && <small>{metadata}</small>}
              {active && <progress value={pct} max={100} aria-label={title} />}
              {failure && <p className="activity-error">{failure}</p>}
              {source && source !== title && (
                <details>
                  <summary>Source</summary>
                  <p>{source}</p>
                </details>
              )}
            </div>
            <span
              className="activity-state"
              data-alert={alert}
              data-finished={status === 'completed' || status.endsWith('_completed')}
            >
              {label}
              {active && ' · ' + Math.round(pct) + '%'}
            </span>
            {canChange && (
              <div className="activity-actions">
                <button
                  className="icon"
                  disabled={busy}
                  title={paused ? 'Resume' : 'Pause'}
                  aria-label={(paused ? 'Resume ' : 'Pause ') + title}
                  onClick={() => change('queue/' + row.id + (paused ? '/resume' : '/pause'))}
                >
                  {paused ? <Play /> : <Pause />}
                </button>
                {row.clientType !== 'nzbget' && (
                  <button
                    className="icon"
                    disabled={busy}
                    title="Cancel download"
                    aria-label={'Cancel ' + title}
                    onClick={() => {
                      if (window.confirm('Cancel “' + title + '” and keep its files?'))
                        void change('queue/' + row.id, 'DELETE')
                    }}
                  >
                    <X />
                  </button>
                )}
              </div>
            )}
          </article>
        )
      })}
      {meta && meta.lastPage > 1 && (
        <div className="activity-pages">
          <button disabled={page <= 1} onClick={() => setPage(page - 1)}>
            Previous
          </button>
          <span>
            {page} / {meta.lastPage} · {meta.total.toLocaleString()} total
          </span>
          <button disabled={page >= meta.lastPage} onClick={() => setPage(page + 1)}>
            Next
          </button>
        </div>
      )}
    </section>
  )
}

type Duplicate = {
  pauseId: string
  keepId: string
  title: string
  progress: number
  keepProgress: number
}
type Requests = {
  total: number
  lastPage: number
  running: boolean
  items: { id: string; title: string; section: string; hasProfile: boolean }[]
}
type Preview = {
  found: boolean
  message?: string
  confirmToken: string
  client: { name: string }
  profile: string
  release: { title: string; score: number; indexer: string }
}
type Debug = {
  counts: { enabledClients: number; untracked: number; missingOutput: number }
  monitor: { enabled: boolean; paused: boolean }
}
function Maintenance({
  request,
  writable,
  disabled,
  reload,
}: {
  request: Api
  writable: boolean
  disabled: boolean
  reload: () => Promise<void>
}) {
  const [open, setOpen] = useState(false)
  const [page, setPage] = useState(1)
  const [id, select] = useState('')
  const [preview, setPreview] = useState<Preview>()
  const [dupes, setDupes] = useState<Duplicate[]>()
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const busy = disabled || loading
  const debug = useQuery({
    enabled: open,
    queryKey: ['queue', 'debug'],
    queryFn: ({ signal }) => request<Debug>('queue/debug', undefined, signal),
    staleTime: 0,
  })
  const requests = useQuery({
    enabled: open,
    queryKey: ['queue', 'requested', page],
    queryFn: ({ signal }) =>
      request<Requests>('queue/requested-status?page=' + page, undefined, signal),
    staleTime: 0,
  })
  const status = requests.data
  const item =
    status?.items.find((i) => i.id === id) ??
    status?.items.find((i) => i.hasProfile) ??
    status?.items[0]
  const data = debug.data
  function reset() {
    setPreview(undefined)
    setError('')
    setNotice('')
  }
  async function action(work: () => Promise<void>) {
    if (!writable || busy) return
    setLoading(true)
    reset()
    try {
      await work()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Queue action unavailable.')
    } finally {
      setLoading(false)
    }
  }
  async function review() {
    const data = await request<{ duplicates: Duplicate[] }>('queue/deduplicate', {})
    setDupes(data.duplicates)
  }
  async function refresh() {
    await Promise.all([reload(), requests.refetch(), debug.refetch()])
  }
  return (
    <details className="activity-manage" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>Requests and queue checks</summary>
      {data && (
        <p>
          Monitor {data.monitor.paused ? 'paused' : data.monitor.enabled ? 'on' : 'off'}
          {' · '}
          {data.counts.enabledClients} {data.counts.enabledClients === 1 ? 'client' : 'clients'}{' '}
          enabled
          {' · '}
          {data.counts.untracked} untracked
          {' · '}
          {data.counts.missingOutput} missing output paths
        </p>
      )}
      {status && (
        <div className="activity-maint-row">
          <strong>{status.total} missing requests</strong>
          {item && (
            <select
              aria-label="Library request"
              disabled={busy}
              value={item.id}
              onChange={(e) => {
                select(e.target.value)
                reset()
              }}
            >
              {status.items.map((entry) => (
                <option key={entry.id} value={entry.id}>
                  {entry.title}
                  {entry.hasProfile ? '' : ' · No profile'}
                </option>
              ))}
            </select>
          )}
          {item && writable && (
            <button
              disabled={busy || status.running || !item.hasProfile}
              onClick={() =>
                action(async () => {
                  const result = await request<Preview>('queue/search-requested', {
                    itemId: item.id,
                  })
                  if (result.found) setPreview(result)
                  else setNotice(result.message || 'No eligible results.')
                })
              }
            >
              Preview match
            </button>
          )}
        </div>
      )}
      {status && (page > 1 || page < status.lastPage) && (
        <div className="activity-maint-row">
          <button
            disabled={busy || page <= 1}
            onClick={() => {
              reset()
              setPage(page - 1)
            }}
          >
            Previous
          </button>
          <button
            disabled={busy || page >= status.lastPage}
            onClick={() => {
              reset()
              setPage(page + 1)
            }}
          >
            Next
          </button>
        </div>
      )}
      {item && !item.hasProfile && (
        <p>Assign a quality profile or use Find releases on the library item.</p>
      )}
      {preview && (
        <div className="activity-maint-row">
          <div>
            <strong>{preview.release.title}</strong>
            <p>
              {preview.profile} · {preview.release.score} pts · {preview.release.indexer} →{' '}
              {preview.client.name}
            </p>
          </div>
          <button
            className="primary"
            disabled={busy}
            onClick={() =>
              action(async () => {
                await request('queue/search-requested', { confirmToken: preview.confirmToken })
                setNotice('Added to queue.')
                await refresh()
              })
            }
          >
            Confirm download
          </button>
          <button disabled={busy} onClick={reset}>
            Cancel
          </button>
        </div>
      )}
      {writable && (
        <div className="activity-maint-row">
          <button disabled={busy} onClick={() => action(review)}>
            Check duplicates
          </button>
          {dupes?.length === 0 && <p>No exact duplicates on the same client.</p>}
        </div>
      )}
      {dupes?.map((d) => (
        <div key={d.pauseId} className="activity-maint-row">
          <div>
            <strong>{d.title}</strong>
            <p>Keep {d.keepProgress}% running. You can resume the other copy later.</p>
          </div>
          <button
            disabled={busy}
            onClick={() =>
              action(async () => {
                await request('queue/deduplicate', { pauseId: d.pauseId, keepId: d.keepId })
                await Promise.all([review(), refresh()])
              })
            }
          >
            Pause copy at {d.progress}%
          </button>
        </div>
      ))}
      {loading && <p role="status">Checking queue…</p>}
      {notice && <p role="status">{notice}</p>}
      {(error || debug.error || requests.error) && (
        <p role="alert">{error || debug.error?.message || requests.error?.message}</p>
      )}
    </details>
  )
}
