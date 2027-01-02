import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ChevronRight, SlidersHorizontal } from 'lucide-react'
import type { Api } from './api'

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
export function Maintenance({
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
      <summary>
        <SlidersHorizontal /> Troubleshooting <ChevronRight />
      </summary>
      {data && (
        <div className="activity-diagnostics">
          <span>
            Monitor <b>{data.monitor.paused ? 'Paused' : data.monitor.enabled ? 'On' : 'Off'}</b>
          </span>
          <span>
            Enabled clients <b>{data.counts.enabledClients}</b>
          </span>
          <span>
            Untracked <b>{data.counts.untracked}</b>
          </span>
          <span>
            Missing output paths <b>{data.counts.missingOutput}</b>
          </span>
        </div>
      )}
      {status && (
        <div className="activity-maint-row">
          <strong>{status.total} requests without a file</strong>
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
