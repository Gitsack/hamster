import { useState } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import {
  Activity,
  ArchiveRestore,
  ArrowRight,
  CircleCheck,
  CircleAlert,
  Clock3,
  Database,
  Download,
  Folder,
  HardDrive,
  Pause,
  Play,
  RefreshCw,
  Trash2,
} from 'lucide-react'
import type { Api } from './api'
import { formatDate } from './formatDate'
import { clientNames } from './labels'
import type { User } from './types'
import { useActivityCounts } from './DownloadSummary'
import './system.css'

type Props = { request: Api; writable: boolean; user: User }
type Info = { platform: string; arch: string; version: string; uptime: number }
type Health = {
  level: string
  checkedAt: string
  checks: { name: string; status: string; latencyMs?: number }[]
  rootFolders: { name: string; path: string; status: string; problem?: string | null }[]
}
type Scheduled = {
  id: string
  name: string
  type: string
  lastRunAt: string | null
  lastStatus: string | null
  lastDurationMs?: number | null
}
type Monitor = Omit<Scheduled, 'lastRunAt'> & {
  enabled: boolean
  paused: boolean
  isRunning: boolean
  intervalSeconds: number
  lastFinishedMs?: number | null
}
type Archive = { name: string; createdAt: string | null; size: number }
type Backups = {
  restoreEnabled?: boolean
  directory: string | null
  running: boolean
  backups: Archive[]
}
const tabs = [
  { href: '#/tools/system', label: 'Health', icon: Activity },
  { href: '#/tools/system/tasks', label: 'Tasks', icon: Clock3 },
  { href: '#/tools/system/backups', label: 'Backups', icon: HardDrive },
]

function stamp(date: string | number | null) {
  return formatDate(date, 'long') || 'Date unknown'
}

function size(bytes: number) {
  if (bytes < 1024) return bytes + ' B'
  if (bytes < 1048576) return (bytes / 1024).toFixed(1) + ' KiB'
  if (bytes < 1073741824) return (bytes / 1048576).toFixed(2) + ' MiB'
  return (bytes / 1073741824).toFixed(2) + ' GiB'
}

function duration(ms?: number | null) {
  if (ms == null) return ''
  return ' · ' + (ms < 1000 ? ms + ' ms' : (ms / 1000).toFixed(1) + ' s')
}

function Status({ ok, good, bad }: { ok: boolean; good: string; bad: string }) {
  const Icon = ok ? CircleCheck : CircleAlert
  return (
    <span className="sys-status" data-ok={ok}>
      <Icon />
      {ok ? good : bad}
    </span>
  )
}

const problems: Record<string, string> = {
  stalled: 'Not responding',
  unmounted: 'Not mounted',
}

function Storage({ report }: { report: Health }) {
  const db = report.checks.find((c) => c.name === 'database')
  const folders = report.rootFolders
  const issues = folders.filter((f) => f.status !== 'ok')
  return (
    <>
      <div className="sys-row">
        <Database />
        <div>
          <strong>PostgreSQL</strong>
          <p>
            Checked {stamp(report.checkedAt)}
            {duration(db?.latencyMs)}
          </p>
        </div>
        <Status
          ok={db?.status === 'ok'}
          good="Connected"
          bad={db ? 'Unavailable' : 'Not checked'}
        />
      </div>
      <div className="sys-title">
        <h2>Library folders</h2>
        <a href="#/tools/media">
          Manage folders <ArrowRight />
        </a>
      </div>
      {!folders.length && <p>Add a library folder to check storage access.</p>}
      {!!issues.length && (
        <p role="alert">
          Check that the storage below is on, mounted and readable. Imports into these folders wait
          until it returns. Other folders are not affected.
        </p>
      )}
      {[...issues, ...folders.filter((f) => f.status === 'ok')].map((folder) => (
        <div className="sys-row" key={folder.path}>
          <Folder />
          <div>
            <strong>{folder.name}</strong>
            <code>{folder.path}</code>
            {folder.problem === 'unmounted' && (
              <>
                <p>
                  Imports into this folder are paused. Hamster has files registered here but found
                  none of them.
                </p>
                <ul>
                  <li>
                    <b>Storage disconnected?</b> Reconnect it. Waiting imports continue by
                    themselves.
                  </li>
                  <li>
                    <b>Files deleted, moved or renamed on purpose?</b> Check that the storage is
                    connected, then put an empty file named <code>hamster-library.txt</code> in this
                    folder.
                  </li>
                </ul>
              </>
            )}
          </div>
          <Status
            ok={folder.status === 'ok'}
            good="Readable"
            bad={problems[folder.problem ?? ''] ?? 'Unreadable'}
          />
        </div>
      ))}
    </>
  )
}

function TaskHistory({ tasks }: { tasks: Scheduled[] }) {
  const [query, setQuery] = useState('')
  const [failed, setFailed] = useState(false)
  const failures = tasks.filter((task) => task.lastStatus === 'failed')
  const matches = (failed ? failures : tasks)
    .filter((task) =>
      [task.name, task.type, task.lastStatus]
        .join(' ')
        .toLowerCase()
        .includes(query.trim().toLowerCase())
    )
    .sort(
      (a, b) =>
        Number(b.lastStatus === 'failed') - Number(a.lastStatus === 'failed') ||
        (b.lastRunAt ?? '').localeCompare(a.lastRunAt ?? '')
    )
  if (!tasks.length) return null
  return (
    <>
      <div className="sys-title">
        <h2>Previous task history</h2>
        <small>
          {matches.length} of {tasks.length}
        </small>
      </div>
      <p>
        These are the last results recorded by the original server. They do not reflect current
        server health.
      </p>
      <div className="sys-filters">
        <input
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Find a task"
          aria-label="Find a task"
        />
        <button aria-pressed={failed} onClick={() => setFailed(!failed)}>
          Failed ({failures.length})
        </button>
      </div>
      {!matches.length && (
        <p role="status">
          No matching tasks.{' '}
          <button
            onClick={() => {
              setQuery('')
              setFailed(false)
            }}
          >
            Clear filters
          </button>
        </p>
      )}
      {matches.map((task) => (
        <div className="sys-row" key={task.id}>
          <div>
            <strong>{task.name}</strong>
            <p>
              {task.lastRunAt ? stamp(task.lastRunAt) + duration(task.lastDurationMs) : 'Never run'}
            </p>
          </div>
          {task.lastStatus === 'success' || task.lastStatus === 'failed' ? (
            <Status ok={task.lastStatus === 'success'} good="Succeeded" bad="Failed" />
          ) : (
            <small>{task.lastStatus}</small>
          )}
        </div>
      ))}
    </>
  )
}

function Archives({
  data,
  writable,
  busy,
  perform,
}: {
  data: Backups
  writable: boolean
  busy: boolean
  perform: (action: ArchiveAction) => void
}) {
  const [query, setQuery] = useState('')
  const term = query.trim().toLowerCase()
  const matches = data.backups.filter((file) =>
    [file.name, file.createdAt?.slice(0, 10), stamp(file.createdAt)]
      .join(' ')
      .toLowerCase()
      .includes(term)
  )
  if (!data.directory)
    return (
      <p>
        Set <code>BACKUP_PATH</code> to a dedicated directory outside the media and web folders to
        enable backups.
      </p>
    )
  function confirmAction(file: Archive, kind: 'restore' | 'delete') {
    const target = file.name + ' (' + stamp(file.createdAt) + ')'
    const message =
      kind === 'restore'
        ? 'Restore ' +
          target +
          ' to the configured empty recovery database? The running library will stay unchanged.'
        : 'Permanently delete ' + target + '? This cannot be undone.'
    if (confirm(message)) perform({ kind, file })
  }
  return (
    <>
      <div className="sys-location">
        <strong>
          {data.backups.length} {data.backups.length === 1 ? 'archive' : 'archives'} ·{' '}
          {size(data.backups.reduce((sum, file) => sum + file.size, 0))}
        </strong>
        <code>{data.directory}</code>
      </div>
      <p>
        Keep archives private. They include account data and client credentials. Media files are
        excluded.
      </p>
      {data.running && <p role="status">A backup operation is running.</p>}
      {(data.backups.length > 1 || query) && (
        <input
          type="search"
          aria-label="Find a backup"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Find by filename or date"
        />
      )}
      {!matches.length && (
        <p role="status">{term ? 'No matching archives.' : 'No database archives yet.'}</p>
      )}
      {matches.map((file) => (
        <div className="sys-row sys-archive" key={file.name}>
          <div>
            <strong>{stamp(file.createdAt)}</strong> <small> · {size(file.size)}</small>
            <code>{file.name}</code>
          </div>
          <div className="sys-actions">
            <a
              download={file.name}
              href={'/api/v1/system/backup/' + encodeURIComponent(file.name) + '/download'}
              aria-label={'Download ' + file.name}
            >
              <Download /> Download
            </a>
            {writable && data.restoreEnabled && (
              <button
                aria-label={'Restore copy of ' + file.name}
                disabled={busy}
                onClick={() => confirmAction(file, 'restore')}
              >
                <ArchiveRestore />
                Restore copy
              </button>
            )}
            {writable && (
              <button
                className="icon sys-delete"
                disabled={busy}
                aria-label={'Delete archive ' + file.name}
                title="Delete archive"
                onClick={() => confirmAction(file, 'delete')}
              >
                <Trash2 />
              </button>
            )}
          </div>
        </div>
      ))}
    </>
  )
}

type ArchiveAction = { kind: 'create' } | { kind: 'restore' | 'delete'; file: Archive }

export default function System({ request, user, writable }: Props) {
  const route = location.hash.split('?')[0]
  const current = tabs.find((tab) => tab.href === route) ?? tabs[0]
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
  const backups = useQuery({
    queryKey: ['system', 'backup'],
    queryFn: ({ signal }) => request<Backups>('system/backup', undefined, signal),
    refetchInterval: (query) => (query.state.data?.running ? 5000 : false),
  })
  const activity = useActivityCounts(request, user)
  const monitor = tasks.data?.tasks.find((task) => task.id === 'download-monitor')
  const failed = monitor?.lastStatus === 'failed'
  const counts = activity.isError ? undefined : activity.data
  const state = monitor?.isRunning
    ? 'Running'
    : monitor?.paused
      ? 'Paused'
      : monitor?.enabled
        ? 'Every ' + monitor.intervalSeconds + ' seconds'
        : 'Manual only'
  const jobs = useMutation({
    mutationFn: async (action: 'run' | 'pause' | 'resume') => {
      if (action === 'run') {
        await request('system/tasks/download-monitor/run', undefined, undefined, 'POST')
        return 'Download monitor finished.'
      }
      await request(
        'system/tasks/download-monitor',
        { enabled: action === 'resume' },
        undefined,
        'PUT'
      )
      return action === 'resume' ? 'Monitoring resumed.' : 'Monitoring paused.'
    },
    onSettled: async () => {
      await Promise.all([tasks.refetch(), activity.refetch()])
    },
  })
  const archive = useMutation({
    mutationFn: async (action: ArchiveAction) => {
      if (action.kind === 'create') {
        await request('system/backup', undefined, undefined, 'POST')
        return 'Database backup created.'
      }
      const restore = action.kind === 'restore'
      const name = action.file.name
      const result = await request<{ database: string }>(
        'system/backup/' + encodeURIComponent(name) + (restore ? '/restore' : ''),
        { confirm: name },
        undefined,
        restore ? 'POST' : 'DELETE'
      )
      return restore
        ? 'Restored to ' + result.database + '. The running library is unchanged.'
        : 'Archive deleted.'
    },
    onSettled: async () => {
      await backups.refetch()
    },
  })
  const busy = archive.isPending || !!backups.data?.running
  const checks = [health, info, tasks, activity, backups]
  return (
    <div className="sys">
      <nav className="section-tabs" aria-label="System settings">
        {tabs.map(({ label, href, icon: Icon }) => (
          <a key={href} href={href} aria-current={current.href === href ? 'page' : undefined}>
            <Icon />
            {label}
          </a>
        ))}
      </nav>
      {current === tabs[0] && (
        <section>
          <div className="sys-title">
            <h2>Server health</h2>
            <button
              disabled={checks.some((q) => q.isFetching)}
              onClick={() => {
                for (const q of checks) void q.refetch()
              }}
            >
              <RefreshCw /> Check again
            </button>
          </div>
          {info.data && (
            <p>
              Hamster {info.data.version} · {info.data.platform} / {info.data.arch} · Up{' '}
              {Math.floor(info.data.uptime / 3600)}h {Math.floor(info.data.uptime / 60) % 60}m
            </p>
          )}
          {info.error && <p role="alert">Server details unavailable. {info.error.message}</p>}
          {health.isPending && <p role="status">Checking database and storage…</p>}
          {health.error ? (
            <p role="alert">{health.error.message}</p>
          ) : (
            health.data && <Storage report={health.data} />
          )}
          <div className="sys-title">
            <h2>Downloads</h2>
            <a href="#/tools/activity">
              Open queue <ArrowRight />
            </a>
          </div>
          {activity.error && <p role="alert">Queue unavailable. {activity.error.message}</p>}
          {counts?.unreachable?.map((client, i) => (
            <div key={i} className="sys-row">
              <div>
                <strong>{client.name}</strong>
                <p>{clientNames[client.type] ?? client.type}</p>
              </div>
              <Status ok={false} good="" bad="Unreachable" />
            </div>
          ))}
          {!!counts?.unreachable?.length && (
            <a href="#/tools/download-clients">
              Check download clients <ArrowRight />
            </a>
          )}
          {counts && (
            <div className="sys-actions">
              {!!counts.failed && (
                <a className="sys-failure" href="#/tools/activity/failed?severity=attention">
                  {counts.failed} failed <ArrowRight />
                </a>
              )}
              {!!counts.stuckImporting && (
                <a className="sys-failure" href="#/tools/activity/importing">
                  {counts.stuckImporting} stuck importing <ArrowRight />
                </a>
              )}
              <small>
                {counts.active} active · {counts.importing} importing
              </small>
            </div>
          )}
          {tasks.error && <p role="alert">{tasks.error.message}</p>}
          {monitor && !tasks.error && (
            <a className="sys-row" href={tabs[1].href}>
              <div>
                <strong>{monitor.name}</strong>
                <p>{state}</p>
              </div>
              {failed && <Status ok={false} good="" bad="Last run failed" />}
              <ArrowRight />
            </a>
          )}
          <a className="sys-row" href={tabs[2].href}>
            <div>
              <strong>Database backups</strong>
              <p>
                {backups.error
                  ? backups.error.message
                  : !backups.data
                    ? 'Checking archives…'
                    : busy
                      ? 'Backup operation in progress'
                      : !backups.data.directory
                        ? 'Not configured'
                        : backups.data.backups.length
                          ? 'Latest · ' + stamp(backups.data.backups[0].createdAt)
                          : 'No backups yet'}
              </p>
            </div>
            <ArrowRight />
          </a>
        </section>
      )}
      {current === tabs[1] && (
        <section>
          <h2>Scheduled tasks</h2>
          {tasks.isPending && <p role="status">Loading tasks…</p>}
          {tasks.error ? (
            <p role="alert">
              {tasks.error.message} <button onClick={() => void tasks.refetch()}>Retry</button>
            </p>
          ) : monitor ? (
            <>
              <div className="sys-row">
                <div>
                  <strong>{monitor.name}</strong>
                  <p>{state}</p>
                </div>
                {writable && (
                  <div className="sys-actions">
                    {monitor.enabled && (
                      <button
                        disabled={jobs.isPending}
                        onClick={() => jobs.mutate(monitor.paused ? 'resume' : 'pause')}
                      >
                        {monitor.paused ? (
                          <>
                            <Play /> Resume
                          </>
                        ) : (
                          <>
                            <Pause /> Pause
                          </>
                        )}
                      </button>
                    )}
                    <button
                      className="primary"
                      disabled={jobs.isPending || monitor.isRunning}
                      onClick={() => jobs.mutate('run')}
                    >
                      <RefreshCw /> Run now
                    </button>
                  </div>
                )}
              </div>
              {monitor.lastFinishedMs != null ? (
                <div className="sys-actions">
                  <Status ok={!failed} good="Succeeded" bad="Failed" />
                  <small>
                    Last run {stamp(monitor.lastFinishedMs)}
                    {duration(monitor.lastDurationMs)}
                  </small>
                </div>
              ) : (
                <p>No runs recorded since startup.</p>
              )}
              {failed && (
                <a href="#/tools/download-clients">
                  Check download clients <ArrowRight />
                </a>
              )}
              <p>
                {monitor.enabled ? (
                  'A pause lasts until you resume monitoring or restart the server.'
                ) : (
                  <>
                    Start the server with <code>HAMSTER_JOBS=1</code> to check downloads
                    automatically.
                  </>
                )}
              </p>
            </>
          ) : (
            tasks.data && <p>No monitor configured.</p>
          )}
          {jobs.isPending && <p role="status">Updating the download monitor…</p>}
          {jobs.error && <p role="alert">{jobs.error.message}</p>}
          {jobs.isSuccess && <p role="status">{jobs.data}</p>}
          {tasks.data && <TaskHistory tasks={tasks.data.legacyTasks} />}
        </section>
      )}
      {current === tabs[2] && (
        <section>
          <div className="sys-title">
            <h2>Database backups</h2>
            {writable && backups.data?.directory && !backups.error && (
              <button
                className="primary"
                disabled={busy}
                onClick={() => archive.mutate({ kind: 'create' })}
              >
                Create backup
              </button>
            )}
          </div>
          {archive.isPending && (
            <p role="status">
              {archive.variables.kind === 'create'
                ? 'Creating backup…'
                : archive.variables.kind === 'restore'
                  ? 'Restoring copy…'
                  : 'Deleting archive…'}
            </p>
          )}
          {archive.error && <p role="alert">{archive.error.message}</p>}
          {archive.isSuccess && <p role="status">{archive.data}</p>}
          {backups.isPending && <p role="status">Checking archives…</p>}
          {backups.error ? (
            <p role="alert">
              {backups.error.message} <button onClick={() => void backups.refetch()}>Retry</button>
            </p>
          ) : (
            backups.data && (
              <Archives
                data={backups.data}
                writable={writable}
                busy={busy}
                perform={archive.mutate}
              />
            )
          )}
        </section>
      )}
    </div>
  )
}
