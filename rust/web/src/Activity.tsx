import { useEffect, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { RefreshCw, Pause, Play, X, Inbox } from 'lucide-react'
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
  media?: { movieTitle?: string; albumTitle?: string; tvShowTitle?: string; bookTitle?: string }
  createdAt?: string
  completedAt?: string
  updatedAt?: string
}
type Page = { data: Entry[]; meta?: { lastPage: number; currentPage: number; total: number } }
type Tab = 'Queue' | 'Importing' | 'Failed' | 'Completed' | 'History'
const tabs: Tab[] = ['Queue', 'Importing', 'Failed', 'Completed', 'History']
const commands = ['sabnzbd', 'nzbget', 'transmission', 'qbittorrent', 'deluge']

function size(value?: string) {
  if (value == null) return ''
  const n = Number(value)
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
  const [tab, setTab] = useState<Tab>(
    () => tabs.find((tab) => location.hash.endsWith('/' + tab.toLowerCase())) ?? 'Queue'
  )
  const [page, setPage] = useState(1)
  const [severity, setSeverity] = useState('all')
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const manage = writable && user.isAdmin
  const counts = useQuery({
    queryKey: ['activityCounts', user.id],
    queryFn: ({ signal }) => request<Counts>('activity/counts', undefined, signal),
    refetchInterval: 15000,
  })
  const url = path(tab, page, severity)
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
      await Promise.all([rows.refetch(), counts.refetch()])
      setBusy(false)
    }
  }
  return (
    <section className="activity-panel">
      <div className="activity-controls">
        <div className="activity-tabs">
          {tabs.map((label) => (
            <button
              key={label}
              aria-pressed={tab === label}
              onClick={() => {
                setTab(label)
                setPage(1)
                setNotice('')
              }}
            >
              {label}
              {badges?.[label] != null && <span>{badges[label]}</span>}
            </button>
          ))}
        </div>
        <button disabled={busy} onClick={() => change(manage ? 'queue/refresh' : undefined)}>
          <RefreshCw />
          {manage ? 'Sync clients' : 'Refresh'}
        </button>
      </div>
      {stats && stats.stuckImporting > 0 && (
        <p className="activity-warning">
          {stats.stuckImporting} imports have had no updates for ten minutes.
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
              onChange={(e) => {
                setSeverity(e.target.value)
                setPage(1)
              }}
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
              ? 'No events yet'
              : 'No ' + tab.toLowerCase() + ' downloads'}
        </div>
      )}
      {rows.data?.data.map((row) => {
        const active = tab === 'Queue'
        const paused = row.status === 'paused'
        const canChange = active && manage && row.clientType && commands.includes(row.clientType)
        const title =
          row.title ||
          row.sourceTitle ||
          row.media?.movieTitle ||
          row.media?.tvShowTitle ||
          row.media?.albumTitle ||
          row.media?.bookTitle ||
          'Library event'
        const label = (
          row.stuck ? 'Needs attention' : row.eventType || row.status || ''
        ).replaceAll('_', ' ')
        const pct = Math.min(100, Math.max(0, Number(row.progress) || 0))
        return (
          <article className="activity-row" key={row.id}>
            <div className="activity-main">
              <strong>{title}</strong>
              <small>
                {[
                  row.downloadClient,
                  size(row.size),
                  active && row.remaining != null ? size(row.remaining) + ' left' : null,
                  active && row.eta ? Math.ceil(row.eta / 60) + ' min' : null,
                  !active && date(row.completedAt || row.updatedAt || row.createdAt),
                ]
                  .filter(Boolean)
                  .join(' · ')}
              </small>
              {active && <progress value={pct} max={100} aria-label={title} />}
              {row.errorMessage && <p>{row.errorMessage}</p>}
            </div>
            <span
              className="activity-state"
              data-alert={
                row.severity === 'error' || row.stuck || row.eventType?.endsWith('_failed')
              }
            >
              {label}
              {active && ' · ' + Math.round(pct) + '%'}
            </span>
            {canChange && (
              <div>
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
            {page} / {meta.lastPage}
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
          {data.counts.enabledClients} enabled clients · Monitor{' '}
          {data.monitor.paused ? 'paused' : data.monitor.enabled ? 'on' : 'off'} ·{' '}
          {data.counts.untracked} untracked · {data.counts.missingOutput} missing output paths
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
