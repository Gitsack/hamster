import { useEffect, useRef, useState, type ReactNode } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Archive,
  ArchiveRestore,
  ArrowRight,
  CircleAlert,
  Flag,
  FolderInput,
  History,
  Inbox,
  ListVideo,
  Pause,
  Play,
  RefreshCw,
  Search,
  WifiOff,
  X,
} from 'lucide-react'
import type { Api } from './api'
import { EntryRow, dayLabel, historyPath } from './ActivityRow'
import { Maintenance } from './ActivityChecks'
import { useActivityCounts, type Counts } from './DownloadSummary'
import {
  type Entry,
  batchTargets,
  filterTransfers,
  historyScope,
  importStep,
  mediaTarget,
  runBatch,
} from './queue'
import { ReleaseDialog } from './ReleaseDialog'
import { useSetup } from './SetupChecklist'
import { OpenReports, reportsPath, useOpenReports } from './ReportProblem'
import { useOutcomeFocus } from './useOutcomeFocus'
import type { User, Target } from './types'
import './activity.css'

type Props = { user: User; request: Api; writable: boolean }
type Page = { data: Entry[]; meta?: { lastPage: number; currentPage: number; total: number } }
type Tab = 'Queue' | 'Failed' | 'History'

export const eventFilters = [
  { id: 'all', label: 'All events', events: '' },
  { id: 'grabbed', label: 'Grabbed', events: 'grabbed' },
  { id: 'downloaded', label: 'Downloaded', events: 'download_completed' },
  { id: 'imported', label: 'Imported', events: 'import_completed' },
  { id: 'failures', label: 'Failures', events: 'download_failed,import_failed' },
  { id: 'download-failed', label: 'Download failures', events: 'download_failed' },
  { id: 'import-failed', label: 'Import failures', events: 'import_failed' },
  { id: 'deleted', label: 'Deleted', events: 'deleted' },
  { id: 'renamed', label: 'Renamed', events: 'renamed' },
]
/** Filters offered as tabs. The rest stay reachable by link and light up their parent. */
const mainFilters = ['all', 'grabbed', 'downloaded', 'imported', 'failures', 'deleted', 'renamed']
const activityPath = '#/tools/activity'
const failedPath = activityPath + '/failed'

export function ActivityNavigation({
  request,
  user,
  tab,
  counts,
}: {
  request: Api
  user: User
  tab: 'Queue' | 'Failed' | 'Imports' | 'History' | 'Reports'
  counts?: Counts
}) {
  const reports = useOpenReports(request, user)
  const stuck =
    (counts?.stalled ?? 0) + (counts?.stuckImporting ?? 0) + (counts?.unreachable?.length ?? 0)
  const queue = counts && counts.active + counts.importing
  const current = (name: typeof tab) => (tab === name ? 'page' : undefined)
  return (
    <nav className="section-tabs activity-nav" aria-label="Activity">
      <a href={activityPath} aria-current={current('Queue')}>
        <ListVideo />
        Queue
        {(!!queue || !!stuck) && <span data-alert={!!stuck}>{queue || stuck}</span>}
      </a>
      <a href={failedPath} aria-current={current('Failed')}>
        <CircleAlert />
        Failed
        {!!counts?.failed && <span data-alert="true">{counts.failed.toLocaleString()}</span>}
      </a>
      <a href={historyPath} aria-current={current('History')}>
        <History />
        History
      </a>
      {user.isAdmin && (
        <a href="#/tools/imports" aria-current={current('Imports')}>
          <FolderInput />
          Import
          {!!counts?.unmatchedPending && <span>{counts.unmatchedPending.toLocaleString()}</span>}
        </a>
      )}
      <a href={reportsPath} aria-current={current('Reports')}>
        <Flag />
        {user.isAdmin ? 'Reports' : 'My reports'}
        <OpenReports count={reports} />
      </a>
    </nav>
  )
}

/** Three places a file can come from. Waiting downloads are handled in the queue itself. */
export function ImportNavigation({ request, user }: Pick<Props, 'request' | 'user'>) {
  const counts = useActivityCounts(request, user)
  const review = location.hash.startsWith('#/tools/review')
  const library = location.hash.startsWith('#/tools/imports/library')
  const unmatched = counts.data?.unmatchedPending
  return (
    <>
      <ActivityNavigation tab="Imports" user={user} counts={counts.data} request={request} />
      <nav className="subtabs activity-switch" aria-label="Import source">
        <a href="#/tools/imports" aria-current={!review && !library ? 'page' : undefined}>
          Download folder
        </a>
        <a href="#/tools/imports/library" aria-current={library ? 'page' : undefined}>
          Library folders
        </a>
        <a href="#/tools/review" aria-current={review ? 'page' : undefined}>
          Unmatched files
          {!!unmatched && <span>{unmatched.toLocaleString()}</span>}
        </a>
      </nav>
    </>
  )
}

function path(tab: Tab, page: number, severity: string) {
  if (tab === 'Queue') return 'queue'
  const base = tab === 'History' ? 'history?' : 'queue/history?status=failed&severity=' + severity + '&'
  return base + 'limit=40&page=' + page
}

/** Long lists start short. Everything else is one press away. */
function Short({
  rows,
  render,
  noun,
}: {
  rows: Entry[]
  render: (row: Entry) => ReactNode
  noun: string
}) {
  const [all, setAll] = useState(false)
  return (
    <>
      {(all ? rows : rows.slice(0, 6)).map(render)}
      {rows.length > 6 && !all && (
        <button className="activity-rest" onClick={() => setAll(true)}>
          Show all {rows.length} {noun}
        </button>
      )}
    </>
  )
}

function Transfers({
  entries,
  selected,
  manage,
  busy,
  admin,
  batch,
  render,
}: {
  admin: boolean
  entries: Entry[]
  selected: string | null
  manage: boolean
  busy: boolean
  batch: (rows: Entry[], action: 'pause' | 'resume') => void
  render: (row: Entry) => ReactNode
}) {
  const [term, setTerm] = useState('')
  const [status, setStatus] = useState('')
  const [order, setOrder] = useState('')
  const visible = selected
    ? entries.filter((row) => row.id === selected)
    : filterTransfers(entries, term, status, order)
  const running = manage ? batchTargets(visible, 'pause') : []
  const paused = manage ? batchTargets(visible, 'resume') : []
  const filtered = !!(term || status)
  return (
    <section className="activity-group">
      <div className="activity-heading">
        <h2>
          {selected ? 'Selected transfer' : 'Downloading'}
          {!selected && (
            <span aria-live="polite">
              {filtered && visible.length + ' of '}
              {entries.length}
            </span>
          )}
        </h2>
        {selected ? (
          <a href={activityPath}>
            <X /> Show all transfers
          </a>
        ) : (
          <div className="transfer-actions">
            {running.length > 1 && (
              <button disabled={busy} onClick={() => batch(running, 'pause')}>
                <Pause /> Pause {running.length}
              </button>
            )}
            {paused.length > 1 && (
              <button disabled={busy} onClick={() => batch(paused, 'resume')}>
                <Play /> Resume {paused.length}
              </button>
            )}
          </div>
        )}
      </div>
      {!selected && (entries.length > 5 || filtered || order) && (
        <div className="transfer-filters">
          <div className="activity-query">
            <Search />
            <input
              type="search"
              placeholder={admin ? 'Title, release or client' : 'Title'}
              aria-label="Filter transfers"
              maxLength={120}
              value={term}
              onChange={(e) => setTerm(e.target.value)}
            />
          </div>
          <select
            aria-label="Transfer status"
            value={status}
            onChange={(e) => setStatus(e.target.value)}
          >
            <option value="">All statuses</option>
            <option value="downloading">Downloading</option>
            <option value="queued">Queued</option>
            <option value="paused">Paused</option>
          </select>
          <select
            aria-label="Sort transfers"
            value={order}
            onChange={(e) => setOrder(e.target.value)}
          >
            <option value="">Queue order</option>
            <option value="eta">Finishing soon</option>
            <option value="progress">Most progress</option>
            <option value="title">Title A–Z</option>
          </select>
        </div>
      )}
      {visible.length ? (
        <div className="activity-list">{visible.map(render)}</div>
      ) : (
        <div className="activity-clear">
          {selected ? (
            <>
              <strong>This transfer is no longer in the active queue.</strong>
              <a href={historyPath}>Check history</a>
            </>
          ) : (
            <>
              <strong>No matching transfers</strong>
              <button
                onClick={() => {
                  setTerm('')
                  setStatus('')
                }}
              >
                Clear filters
              </button>
            </>
          )}
        </div>
      )}
    </section>
  )
}

export default function Activity({ request, writable, user }: Props) {
  const setup = useSetup(request, user)
  const [route, params] = location.hash.split('?')
  // Links from before the sub-pages were merged still land in the right place.
  const completed = route.endsWith('/completed')
  const tab: Tab = route.endsWith('/failed')
    ? 'Failed'
    : completed || route.endsWith('/history')
      ? 'History'
      : 'Queue'
  const history = tab === 'History',
    overview = tab === 'Queue'
  const query = new URLSearchParams(params)
  const scope = history ? historyScope(query) : undefined
  const selected = overview ? query.get('download') : null
  const fullQueue = overview && !selected
  const filter = eventFilters.find((f) => f.id === (query.get('event') ?? (completed ? 'imported' : ''))) ?? eventFilters[0]
  const severity =
    ['all', 'attention', 'routine', 'archived'].find((s) => s === query.get('severity')) ??
    'attention'
  const archived = severity === 'archived' && tab === 'Failed'
  const term = history || tab === 'Failed' ? query.get('q')?.trim().slice(0, 120) || '' : ''
  const page = Math.max(1, Math.min(100000, Number.parseInt(query.get('page') ?? '', 10) || 1))
  function update(key: string, value: string) {
    const next = new URLSearchParams(query)
    if (key !== 'page') next.delete('page')
    if (value) next.set(key, value)
    else next.delete(key)
    location.hash = (history ? historyPath : route) + (next.size ? '?' + next : '')
  }
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const [pendingSearch, setPendingSearch] = useState(false)
  useEffect(() => setPendingSearch(false), [term, tab])
  const [replacing, setReplacing] = useState('')
  const [copying, setCopying] = useState('')
  const { outcome, follow } = useOutcomeFocus(route + '?' + selected)
  const [undo, setUndo] = useState<{ ids: string[]; restore: boolean } | { batch: string }>()
  const [result, setResult] = useState('')
  const [progress, setProgress] = useState('')
  const stop = useRef(false)
  const leadImport = useRef<() => void>(undefined)
  const [search, setSearch] = useState<{ target?: Target; title: string }>()
  useEffect(() => {
    setNotice('')
    setUndo(undefined)
    setResult('')
    setSearch(undefined)
    return () => {
      stop.current = true
    }
  }, [route, selected])
  const cache = useQueryClient()
  const manage = writable && user.isAdmin
  const counts = useActivityCounts(request, user)
  const stats = counts.data
  const summary = useQuery({
    enabled: history && !scope,
    queryKey: ['activity-summary', user.id],
    queryFn: ({ signal }) =>
      request<{ summary: Record<string, number> }>('history/summary?days=7', undefined, signal),
  })
  const totals = summary.data?.summary
  const failures = (totals?.download_failed ?? 0) + (totals?.import_failed ?? 0)
  const url =
    path(tab, page, severity) +
    (history && filter.events ? '&eventType=' + filter.events : '') +
    (scope ? '&' + scope.param : '') +
    (term ? '&q=' + encodeURIComponent(term) : '')
  const rows = useQuery({
    queryKey: ['activity', user.id, url],
    queryFn: async ({ signal }): Promise<Page> => {
      const data = await request<Entry[] | Page>(url, undefined, signal)
      return Array.isArray(data) ? { data } : data
    },
    refetchOnMount: overview ? 'always' : true,
    refetchInterval: overview ? 10000 : false,
  })
  const attention = useQuery({
    queryKey: ['activity', user.id, 'attention'],
    enabled: fullQueue && !!stats?.failed,
    queryFn: ({ signal }) =>
      request<Page>('queue/history?status=failed&severity=attention&limit=3', undefined, signal),
    refetchInterval: 15000,
  })
  const importing = useQuery({
    queryKey: ['activity', user.id, 'moving'],
    enabled: fullQueue && !!stats?.importing,
    queryFn: ({ signal }) =>
      request<Page>('queue/history?status=importing&limit=200', undefined, signal),
    refetchInterval: 10000,
  })
  const idle = fullQueue && rows.data?.data.length === 0 && !stats?.importing
  const recent = useQuery({
    queryKey: ['activity', user.id, 'recent'],
    enabled: idle,
    queryFn: ({ signal }) =>
      request<Page>('queue/history?status=completed&limit=3', undefined, signal),
  })
  const meta = rows.data?.meta
  useEffect(() => {
    if (meta && meta.lastPage < page) update('page', String(Math.max(meta.lastPage, 1)))
  }, [meta, page])
  async function run(work: () => Promise<void>) {
    if (busy) return
    setBusy(true)
    setNotice('')
    setUndo(undefined)
    setResult('')
    try {
      await work()
    } catch (e) {
      setNotice(e instanceof Error ? e.message : 'Could not update the queue.')
    } finally {
      setProgress('')
      await refreshLists()
      setBusy(false)
    }
  }
  function refreshLists() {
    return Promise.all(
      ['activity', 'activityCounts', 'activity-summary', 'dashboard-queue'].map((key) =>
        cache.invalidateQueries({ queryKey: [key, user.id] })
      )
    )
  }
  function change(endpoint?: string, method = 'POST', body?: object) {
    return run(async () => {
      if (endpoint) await request(endpoint, body, undefined, method)
    })
  }
  function replace(row: Entry) {
    if (!manage || busy) return
    if (
      row.recovery?.outcome === 'unconfirmed' &&
      !confirm(
        'The last replacement may already be in your download client. Look again only if it is not there. Continue?'
      )
    )
      return
    setReplacing(row.id)
    const lead = follow()
    void run(async () => {
      const { message } = await request<{ message: string }>(
        'queue/' + row.id + '/replace',
        undefined,
        undefined,
        'POST'
      )
      setResult(message)
    }).finally(() => {
      setReplacing('')
      // The row may be gone, so take the reader and the keyboard to what happened.
      lead()
    })
  }
  const nameOf = (row: Entry) => mediaTarget(row.media)?.title || row.title || 'the download'
  /** Copies one after the other. The server accepts a single import at a time. */
  async function importRows(jobs: Entry[], file?: string) {
    if (!manage || copying || !jobs.length) return
    setNotice('')
    setResult('')
    setUndo(undefined)
    stop.current = false
    // Copying can take minutes.
    leadImport.current = follow()
    let done = 0
    let problem = ''
    for (const [index, row] of jobs.entries()) {
      if (stop.current) break
      setCopying(row.id)
      if (jobs.length > 1) setProgress('Importing ' + (index + 1) + ' of ' + jobs.length)
      try {
        await request('queue/' + row.id + '/import', file ? { path: file } : {}, undefined, 'POST')
        done++
      } catch (e) {
        problem = e instanceof Error ? e.message : 'The import failed.'
      }
      await refreshLists()
    }
    setCopying('')
    setProgress('')
    void cache.invalidateQueries({ queryKey: ['library'] })
    if (jobs.length === 1) {
      if (done) setResult('Imported ' + nameOf(jobs[0]) + '.')
      else setNotice(nameOf(jobs[0]) + ' was not imported. ' + problem)
    } else
      setResult(
        'Imported ' +
          done +
          ' of ' +
          jobs.length +
          '.' +
          (problem ? ' The others say what they need.' : '')
      )
    leadImport.current()
  }
  function dismiss(row: Entry) {
    if (!manage) return
    if (!confirm('Remove “' + nameOf(row) + '” from the queue? The downloaded files are kept.')) return
    void run(async () => {
      const { message } = await request<{ message: string }>(
        'queue/' + row.id + '/dismiss',
        undefined,
        undefined,
        'POST'
      )
      setResult(message)
    })
  }
  function batch(jobs: Entry[], action: 'pause' | 'resume') {
    const verb = action === 'pause' ? 'Pause' : 'Resume'
    if (!manage || !confirm(verb + ' ' + jobs.length + ' matching downloads?')) return
    stop.current = false
    void run(async () => {
      const message = await runBatch(
        jobs,
        action,
        async (path, index) => {
          setProgress(verb + ' · ' + (index + 1) + ' of ' + jobs.length)
          await request(path, undefined, undefined, 'POST')
        },
        () => stop.current
      )
      setResult(message)
    })
  }
  function archive(ids: string[], restore = archived, undoing = false) {
    if (!manage || !ids.length) return
    if (
      !undoing &&
      ids.length > 1 &&
      !confirm(
        (restore ? 'Restore ' : 'Archive ') +
          ids.length +
          ' matching failures on this page? No files will change.'
      )
    )
      return
    const group = undoing || restore ? 'all' : overview ? 'attention' : severity
    void run(async () => {
      const { count } = await request<{ count: number }>('queue/clear-failed?severity=' + group, {
        ids,
        restore,
      })
      if (count === ids.length && !undoing) setUndo({ ids, restore: !restore })
      const verb = restore ? 'Restored ' : 'Archived '
      setResult(
        verb +
          count +
          (ids.length === 1 ? ' failure.' : ' of ' + ids.length + ' failures.') +
          (count < ids.length ? ' The queue changed. Check the refreshed list.' : '')
      )
    })
  }
  // One request for every match, not just this page. Routine only: failures that
  // need attention are archived one decision at a time.
  function archiveAll(restore: boolean) {
    if (!manage) return
    type Bulk = { count: number; batch?: string; before: number }
    const scope = { restore, ...(term ? { q: term } : {}) }
    void run(async () => {
      const preview = await request<Bulk>('queue/archive-failures', { ...scope, dryRun: true })
      const kind = restore ? 'archived' : 'routine'
      const matching = term ? ' matching “' + term + '”' : ''
      if (!preview.count) return setResult('No ' + kind + ' failures' + matching + '.')
      const amount = preview.count.toLocaleString() + ' ' + kind + ' failure'
      const noun = amount + (preview.count === 1 ? '' : 's') + matching
      if (
        !confirm(
          restore
            ? 'Restore all ' + noun + '? They return to the Failed list.'
            : 'Archive all ' +
                noun +
                '? Failures that need attention stay. Undo, or restore them from Archived. No files will change.'
        )
      )
        return
      const done = await request<Bulk>('queue/archive-failures', {
        ...scope,
        before: preview.before,
      })
      if (done.batch && done.count) setUndo({ batch: done.batch })
      setResult(
        (restore ? 'Restored ' : 'Archived ') +
          done.count.toLocaleString() +
          (done.count === 1 ? ' failure.' : ' failures.')
      )
    })
  }
  function undoAll(batch: string) {
    void run(async () => {
      const { count } = await request<{ count: number }>('queue/archive-failures', {
        restore: true,
        batch,
      })
      setResult('Restored ' + count.toLocaleString() + (count === 1 ? ' failure.' : ' failures.'))
    })
  }
  const render = (row: Entry) => (
    <EntryRow
      key={row.id}
      {...{ row, manage, busy, archived, change, archive, replace }}
      replacing={replacing === row.id}
      admin={user.isAdmin}
      scoped={!!scope || (history && !!term && !mediaTarget(row.media))}
      search={setSearch}
      imports={{ request, running: copying, start: (row, file) => void importRows([row], file), dismiss }}
    />
  )
  const entries = rows.data?.data ?? []
  const searchForm = (
    <form
      className="activity-query"
      role="search"
      key={term}
      onSubmit={(e) => {
        e.preventDefault()
        update('q', String(new FormData(e.currentTarget).get('query') ?? '').trim())
      }}
    >
      <Search />
      <input
        name="query"
        placeholder={history ? 'Search history' : 'Search failures'}
        title={
          history || !user.isAdmin
            ? undefined
            : 'Search all pages by title, release, client or error'
        }
        aria-label={history ? 'Search history' : 'Search failures'}
        defaultValue={term}
        onChange={(e) => setPendingSearch(e.target.value.trim() !== term)}
        maxLength={120}
      />
      {term && (
        <button
          type="button"
          className="icon"
          aria-label="Clear search"
          onClick={() => update('q', '')}
        >
          <X />
        </button>
      )}
      <button type="submit">Search</button>
    </form>
  )
  // Artist and author rows point at one album or book, not the scope itself.
  const focus =
    scope && scope.key !== 'artistId' && scope.key !== 'authorId'
      ? mediaTarget(entries[0]?.media)
      : undefined
  const focusTitle = scope?.key === 'tvShowId' ? entries[0]?.media?.tvShowTitle : focus?.title
  const imports = fullQueue && stats?.importing ? (importing.data?.data ?? []) : []
  const blocked = imports.filter((row) => importStep(row).blocked)
  const moving = imports.filter((row) => !importStep(row).blocked)
  // Stalled transfers move up to what needs attention instead of showing twice.
  const stalled = fullQueue ? entries.filter((row) => row.stalled) : []
  const transfers = stalled.length ? entries.filter((row) => !row.stalled) : entries
  const issues =
    (stats?.failed ?? 0) + stalled.length + blocked.length + (stats?.unreachable?.length ?? 0)
  // Everything one press can try. Rows that wait for a decision are left out.
  const ready = imports.filter((row) => importStep(row).action === 'import')
  const groups = new Map<string, Entry[]>()
  if (history)
    for (const entry of entries) {
      const day = dayLabel(entry.createdAt)
      if (!groups.has(day)) groups.set(day, [])
      groups.get(day)!.push(entry)
    }
  const error =
    rows.error?.message ||
    counts.error?.message ||
    (fullQueue &&
      ((!!stats?.failed && attention.error?.message) ||
        (!!stats?.importing && importing.error?.message)))
  function emptyLabel() {
    if (history)
      return filter.id === 'all' && !term && !scope ? 'No events yet' : 'No matching events'
    if (overview) return 'No active downloads'
    if (term) return 'No matching failures'
    if (archived) return 'No archived failures'
    if (severity === 'attention') return 'No failures need attention'
    if (severity === 'routine') return 'No routine failures'
    return 'No failed downloads'
  }
  const refreshLabel = manage && !history ? 'Sync clients' : 'Refresh'
  const count = (key: string, label: string) => (totals?.[key] ?? 0).toLocaleString() + ' ' + label
  const importAll = manage && ready.length > 1 && (
    <button disabled={!!copying} onClick={() => void importRows(ready)}>
      <FolderInput /> Import all {ready.length}
    </button>
  )
  const lit = mainFilters.includes(filter.id) ? filter.id : 'failures'
  return (
    <section className="activity-panel">
      <div className="activity-controls">
        <ActivityNavigation tab={tab} user={user} counts={stats} request={request} />
        <button
          className="icon activity-sync"
          disabled={busy}
          aria-label={refreshLabel}
          title={
            refreshLabel +
            (rows.dataUpdatedAt
              ? ' · updated ' + new Date(rows.dataUpdatedAt).toLocaleTimeString()
              : '')
          }
          onClick={() => change(manage && !history ? 'queue/refresh' : undefined)}
        >
          <RefreshCw className={busy ? 'activity-spin' : ''} />
        </button>
      </div>
      {history && (
        <>
          {scope && (
            <div className="activity-heading activity-scope">
              <h2>
                {scope.label} history
                {focus && focusTitle && <a href={focus.href}>{focusTitle}</a>}
              </h2>
              <a href={historyPath}>
                <X /> Show all history
              </a>
            </div>
          )}
          <div className="activity-controls">
            <div className="subtabs activity-switch" role="group" aria-label="Filter events">
              {eventFilters
                .filter((f) => mainFilters.includes(f.id))
                .map((f) => (
                  <button
                    key={f.id}
                    aria-pressed={lit === f.id}
                    onClick={() => update('event', f.id === 'all' ? '' : f.id)}
                  >
                    {f.id === 'all' ? 'All' : f.id === 'failures' ? 'Failed' : f.label}
                  </button>
                ))}
            </div>
            {searchForm}
          </div>
          {!scope && totals && (
            <p className="activity-week">
              Last 7 days:{' '}
              {[
                count('grabbed', 'grabbed'),
                count('import_completed', 'imported'),
                failures.toLocaleString() + ' failed',
              ].join(', ')}
            </p>
          )}
        </>
      )}
      {error && (
        <p role="alert">
          {error}
          <button disabled={busy} onClick={() => change()}>
            Retry
          </button>
        </p>
      )}
      <div className="activity-heading activity-result" ref={outcome} tabIndex={-1}>
        {/* Always there, so a result is announced even when focus stays elsewhere. */}
        <p role="status">{!notice && (progress || result)}</p>
        {notice && <p role="alert">{notice}</p>}
        {(notice || progress || result) &&
          (progress ? (
            <button
              onClick={() => {
                stop.current = true
                // This button goes away with the last copy, so lead on from here.
                if (copying) leadImport.current = follow()
              }}
            >
              Stop after this one
            </button>
          ) : (
            <div className="transfer-actions">
              {undo && manage && (
                <button
                  disabled={busy}
                  onClick={() =>
                    'batch' in undo ? undoAll(undo.batch) : archive(undo.ids, undo.restore, true)
                  }
                >
                  Undo
                </button>
              )}
              <button
                className="icon"
                aria-label="Dismiss"
                onClick={() => {
                  setNotice('')
                  setResult('')
                }}
              >
                <X />
              </button>
            </div>
          ))}
      </div>
      {fullQueue && issues > 0 && (
        <section className="activity-group">
          <div className="activity-heading">
            <h2>
              Needs attention <span>{issues}</span>
            </h2>
            {blocked.some((row) => ready.includes(row)) && importAll}
            {!!stats && stats.failed > 3 && (
              <a href={failedPath}>
                All {stats.failed.toLocaleString()} failed <ArrowRight />
              </a>
            )}
          </div>
          <div className="activity-list">
            {stats?.unreachable?.map((c) => (
              <div key={c.name} className="activity-note" data-tone="red">
                <WifiOff />
                <div>
                  <strong>{c.name} unreachable</strong>
                  <p>Downloads on this client can’t be checked right now.</p>
                </div>
                {user.isAdmin && <a href="#/tools/download-clients">Settings</a>}
              </div>
            ))}
            {!!stats?.failed && attention.data?.data.map(render)}
            {stalled.map(render)}
            <Short rows={blocked} render={render} noun="waiting imports" />
            {attention.isFetching && !attention.data && <p role="status">Checking errors…</p>}
          </div>
        </section>
      )}
      {fullQueue && !!moving.length && (
        <section className="activity-group">
          <div className="activity-heading">
            <h2>
              Ready to import <span>{moving.length}</span>
            </h2>
            {!blocked.some((row) => ready.includes(row)) && importAll}
          </div>
          <div className="activity-list">
            <Short rows={moving} render={render} noun="downloads" />
          </div>
        </section>
      )}
      {overview && rows.data && (!!transfers.length || !!selected) && (
        <Transfers
          key={selected}
          entries={transfers}
          {...{ selected, manage, busy, batch, render }}
          admin={user.isAdmin}
        />
      )}
      {tab === 'Failed' && (
        <div className="activity-controls failure-controls">
          <select
            aria-label="Failure type"
            value={severity}
            onChange={(e) => update('severity', e.target.value)}
          >
            <option value="attention">
              Needs attention ({stats?.failed.toLocaleString() ?? '…'})
            </option>
            <option value="routine">
              Routine ({stats?.failedRoutine.toLocaleString() ?? '…'})
            </option>
            <option value="all">
              All failures ({stats ? (stats.failed + stats.failedRoutine).toLocaleString() : '…'})
            </option>
            <option value="archived">Archived ({stats?.archived.toLocaleString() ?? '…'})</option>
          </select>
          {searchForm}
          {manage && severity === 'attention' && entries.length > 1 && (
            <button
              disabled={busy || pendingSearch}
              onClick={() => archive(entries.map((r) => r.id))}
            >
              <Archive /> Archive these {entries.length}
            </button>
          )}
          {manage &&
            severity !== 'attention' &&
            (archived ? !!stats?.archived : !!stats?.failedRoutine) && (
              <button disabled={busy || pendingSearch} onClick={() => archiveAll(archived)}>
                {archived ? <ArchiveRestore /> : <Archive />}
                {archived ? 'Restore all' : 'Archive all routine'}
              </button>
            )}
        </div>
      )}
      {rows.isPending && (
        <div className="activity-skeleton" role="status" aria-label="Loading activity">
          <i />
          <i />
          <i />
        </div>
      )}
      {!selected &&
        rows.data &&
        !entries.length &&
        (!overview || (!moving.length && !importing.isLoading)) && (
          <div className="activity-clear">
            <Inbox />
            <strong>{emptyLabel()}</strong>
            {tab === 'Failed' && term ? (
              <button onClick={() => update('q', '')}>Clear filter</button>
            ) : history && (filter.id !== 'all' || term) ? (
              <a href={historyPath + (scope ? '?' + scope.param : '')}>Clear filters</a>
            ) : overview && setup.missing('clients') ? (
              <>
                <p>Downloads appear here once Hamster can hand releases to a download client.</p>
                <a className="empty-action" href="#/tools/download-clients">
                  Enable a download client
                </a>
              </>
            ) : overview && setup.missing('indexers') ? (
              <>
                <p>Downloads appear here once Hamster has an indexer to search for releases.</p>
                <a className="empty-action" href="#/tools/indexers">
                  Connect an indexer
                </a>
              </>
            ) : overview && !user.isAdmin ? (
              <>
                <p>Downloads for the titles you request appear here.</p>
                <a className="empty-action" href="#/requests">
                  See your requests
                </a>
              </>
            ) : overview ? (
              <>
                <p>New downloads appear here as soon as they reach a client.</p>
                <a className="empty-action" href="#/tools/discover">
                  Find something to download
                </a>
              </>
            ) : null}
          </div>
        )}
      {history
        ? [...groups].map(([day, items]) => (
            <section className="activity-group" key={day}>
              <div className="activity-heading">
                <h2>{day}</h2>
              </div>
              <div className="activity-list">{items.map(render)}</div>
            </section>
          ))
        : !overview &&
          !!entries.length && <div className="activity-list">{entries.map(render)}</div>}
      {idle && !!recent.data?.data.length && (
        <section className="activity-group">
          <div className="activity-heading">
            <h2>Just finished</h2>
            <a href={historyPath + '?event=imported'}>
              View all <ArrowRight />
            </a>
          </div>
          <div className="activity-list">{recent.data.data.map(render)}</div>
        </section>
      )}
      {fullQueue && user.isAdmin && (
        <Maintenance
          request={request}
          writable={writable}
          disabled={busy}
          reload={() => change()}
        />
      )}
      {meta && meta.total > 0 && (
        <div className="activity-pages">
          {meta.lastPage > 1 && (
            <button disabled={page <= 1} onClick={() => update('page', String(page - 1))}>
              Previous
            </button>
          )}
          <span>
            {meta.lastPage > 1 && page + ' / ' + meta.lastPage + ' · '}
            {meta.total.toLocaleString()} total
          </span>
          {meta.lastPage > 1 && (
            <button
              disabled={page >= meta.lastPage}
              onClick={() => update('page', String(page + 1))}
            >
              Next
            </button>
          )}
        </div>
      )}
      {search && (
        <ReleaseDialog
          initialQuery={search.title}
          target={search.target}
          request={request}
          writable={writable}
          close={() => setSearch(undefined)}
        />
      )}
    </section>
  )
}
