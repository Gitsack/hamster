import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { CircleCheck, CircleAlert, Download, Pause, Play, RefreshCw } from 'lucide-react'
import type { Api } from './api'
import './system.css'

type Props = { request: Api; writable: boolean }
type Info = { platform: string; arch: string; version: string; uptime: number }
type Health = {
  level: string
  checkedAt: string
  checks: { name: string; latencyMs: number }[]
  rootFolders: { name: string; path: string; status: string }[]
}
type Scheduled = { id: string; name: string; lastRunAt: string | null; lastStatus: string | null }
type Monitor = Scheduled & {
  enabled: boolean
  paused: boolean
  isRunning: boolean
  intervalSeconds: number
  lastFinishedMs?: number
  lastDurationMs?: number
}
type Backups = {
  restoreEnabled?: boolean
  directory: string | null
  running: boolean
  backups: { name: string; createdAt: string; size: number }[]
}

function stamp(date: string | number) {
  return new Date(date).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })
}
function Check({ ok }: { ok: boolean }) {
  return ok ? (
    <CircleCheck color="var(--green)" aria-label="Available" />
  ) : (
    <CircleAlert color="var(--red)" aria-label="Unavailable" />
  )
}

export default function System({ request, writable }: Props) {
  const [notice, setNotice] = useState('')
  async function archive(name: string, restore: boolean) {
    if (
      !confirm(
        restore
          ? 'Restore this archive to the configured empty recovery database?'
          : 'Permanently delete ' + name + '?'
      )
    )
      return
    setBusy(true)
    setError('')
    setNotice('')
    try {
      const data = await request<{ database: string }>(
        'system/backup/' + encodeURIComponent(name) + (restore ? '/restore' : ''),
        { confirm: name },
        undefined,
        restore ? 'POST' : 'DELETE'
      )
      setNotice(
        restore
          ? 'Restored to ' + data.database + '. The running library is unchanged.'
          : 'Archive deleted.'
      )
      await backups.refetch()
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Operation failed')
    } finally {
      setBusy(false)
    }
  }
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  function useSystem<T>(key: string, interval?: number) {
    return useQuery({
      queryKey: ['system', key],
      queryFn: ({ signal }) => request<T>('system/' + key, undefined, signal),
      refetchInterval: interval,
      retry: false,
    })
  }
  const info = useSystem<Info>('info', 60000)
  const health = useSystem<Health>('health-summary')
  const tasks = useSystem<{ tasks: Monitor[]; legacyTasks: Scheduled[] }>('tasks', 10000)
  const backups = useSystem<Backups>('backup')
  const monitor = tasks.data?.tasks[0]
  async function action(path: string, enabled?: boolean) {
    setBusy(true)
    setError('')
    try {
      await request(
        'system/' + path,
        enabled === undefined ? undefined : { enabled },
        undefined,
        enabled === undefined ? 'POST' : 'PUT'
      )
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Operation failed')
    } finally {
      await Promise.all([tasks.refetch(), backups.refetch()])
      setBusy(false)
    }
  }
  return (
    <div className="sys">
      <div className="sys-title">
        <h2>Server health</h2>
        <button
          disabled={health.isFetching}
          onClick={() => {
            void health.refetch()
            void info.refetch()
          }}
        >
          <RefreshCw />
          Check again
        </button>
      </div>
      {info.data && (
        <p>
          Hamster {info.data.version} · {info.data.platform} / {info.data.arch} · Up{' '}
          {Math.floor(info.data.uptime / 3600)}h {Math.floor(info.data.uptime / 60) % 60}m
        </p>
      )}
      {[info.error, health.error, tasks.error, backups.error].map(
        (e, i) =>
          e && (
            <p key={i} role="alert">
              {e.message}
            </p>
          )
      )}
      {notice && <p role="status">{notice}</p>}
      {error && <p role="alert">{error}</p>}
      {health.isPending && <p role="status">Checking storage…</p>}
      {health.data && (
        <>
          <div className="sys-row">
            <Check ok />
            <strong>PostgreSQL</strong>
            <small>
              {health.data.checks.find((c) => c.name === 'database')?.latencyMs} ms ·{' '}
              {stamp(health.data.checkedAt)}
            </small>
          </div>
          {health.data.rootFolders.map((folder) => (
            <div key={folder.path} className="sys-row">
              <Check ok={folder.status === 'ok'} />
              <strong>{folder.name}</strong>
              <small>{folder.path}</small>
            </div>
          ))}
        </>
      )}
      <h2>Scheduled tasks</h2>
      {monitor && (
        <>
          <div className="sys-title">
            <div>
              <strong>{monitor.name}</strong>
              <p>
                {monitor.isRunning
                  ? 'Running'
                  : monitor.paused
                    ? 'Paused'
                    : monitor.enabled
                      ? 'Every ' + monitor.intervalSeconds + ' seconds'
                      : 'Manual only'}
              </p>
            </div>
            {writable && (
              <div className="sys-actions">
                {monitor.enabled && (
                  <button
                    disabled={busy}
                    onClick={() => action('tasks/download-monitor', monitor.paused)}
                  >
                    {monitor.paused ? (
                      <>
                        <Play />
                        Resume
                      </>
                    ) : (
                      <>
                        <Pause />
                        Pause
                      </>
                    )}
                  </button>
                )}
                <button
                  disabled={busy || monitor.isRunning}
                  onClick={() => action('tasks/download-monitor/run')}
                >
                  Run now
                </button>
              </div>
            )}
          </div>
          {monitor.lastFinishedMs && (
            <p>
              Last run {stamp(monitor.lastFinishedMs)} · {monitor.lastStatus} ·{' '}
              {monitor.lastDurationMs} ms
            </p>
          )}
          {monitor.enabled && (
            <p>Pausing affects future runs until you resume or restart the server.</p>
          )}
        </>
      )}
      {!!tasks.data?.legacyTasks.length && (
        <details>
          <summary>Adonis task history ({tasks.data.legacyTasks.length})</summary>
          <p>These tasks are managed by the original server.</p>
          {tasks.data.legacyTasks.map((t) => (
            <div className="sys-row" key={t.id}>
              <strong>{t.name}</strong>
              <small>
                {t.lastRunAt ? stamp(t.lastRunAt) : 'Never run'} {t.lastStatus}
              </small>
            </div>
          ))}
        </details>
      )}
      <div className="sys-title">
        <h2>Database backups</h2>
        {writable && backups.data?.directory && (
          <button
            className="primary"
            disabled={busy || backups.data.running}
            onClick={() => action('backup')}
          >
            Create backup
          </button>
        )}
      </div>
      {backups.data &&
        (backups.data.directory ? (
          <>
            <p>
              PostgreSQL archives in {backups.data.directory}. Contains account data and client
              credentials. Store privately. Media files are excluded.
            </p>
            {backups.data.backups.length === 0 && <p>No database archives yet.</p>}
            {backups.data.backups.map((file) => (
              <div className="sys-row" key={file.name}>
                <strong>{stamp(file.createdAt)}</strong>
                <small>{(file.size / 1048576).toFixed(2)} MiB</small>
                <a
                  download={file.name}
                  href={'/api/v1/system/backup/' + encodeURIComponent(file.name) + '/download'}
                >
                  <Download />
                  Download
                </a>
                {writable && backups.data?.restoreEnabled && (
                  <button disabled={busy} onClick={() => archive(file.name, true)}>
                    Restore copy
                  </button>
                )}
                {writable && (
                  <button disabled={busy} onClick={() => archive(file.name, false)}>
                    Delete archive
                  </button>
                )}
              </div>
            ))}
          </>
        ) : (
          <p>Configure BACKUP_PATH to enable database backups.</p>
        ))}
    </div>
  )
}
