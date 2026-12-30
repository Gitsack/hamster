import { useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  RefreshCw,
  Flag,
  History,
  ListVideo,
  FolderInput,
  Archive,
  ArchiveRestore,
  CircleCheck,
  CircleAlert,
  Clock3,
  Trash2,
  Search,
  ArrowDownToLine,
  FilePen,
  PackageCheck,
  WifiOff,
  ArrowRight,
  ChevronRight,
  SlidersHorizontal,
  Server,
  type LucideIcon,
  Pause,
  Play,
  X,
  Inbox,
  FolderSearch,
  Download,
  Repeat2,
  TimerOff,
} from 'lucide-react'
import type { Api } from './api'
import { useActivityCounts, type Counts } from './DownloadSummary'
import { formatDate } from './formatDate'
import { CatalogCover } from './CatalogCover'
import {
  type Entry,
  batchTargets,
  canControl,
  canReplace,
  duration,
  replaceLabel,
  episodeCode,
  mediaTarget,
  filterTransfers,
  historyFilter,
  historyScope,
  transferCover,
  runBatch,
  afterReplacing,
  retryItem,
  otherEpisodes,
  pausedMessage,
  resumedMessage,
  pausedRetriesPath,
  untouched,
  type PauseReply,
} from './queue'
import { ReleaseDialog } from './ReleaseDialog'
import { StopDownload } from './StopDownload'
import { useSetup } from './SetupChecklist'
import { OpenReports, reportsPath, useOpenReports } from './ReportProblem'
import type { User, Target } from './types'
import './activity.css'

type Props = { user: User; request: Api; writable: boolean }
type Page = { data: Entry[]; meta?: { lastPage: number; currentPage: number; total: number } }
type Tab = 'Queue' | 'Importing' | 'Failed' | 'Completed' | 'History'
const tabs: Tab[] = ['Queue', 'Importing', 'Failed', 'Completed', 'History']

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
const activityPath = '#/tools/activity'
export const historyPath = activityPath + '/history'
const queueViews = ['Queue', 'Importing', 'Failed', 'Completed'] as const
function queueHref(view: (typeof queueViews)[number]) {
  return view === 'Queue' ? activityPath : activityPath + '/' + view.toLowerCase()
}

export function ImportNavigation({ request, user }: Pick<Props, 'request' | 'user'>) {
  const counts = useActivityCounts(request, user)
  return <ActivityNavigation tab="Imports" user={user} counts={counts.data} request={request} />
}

export function ActivityNavigation({
  request,
  user,
  tab,
  counts,
}: {
  request: Api
  user: User
  tab: 'Queue' | 'Imports' | 'History' | 'Reports'
  counts?: Counts
}) {
  const review = location.hash.startsWith('#/tools/review')
  const reports = useOpenReports(request, user)
  const outages = counts?.unreachable?.length ?? 0
  const alert = counts && counts.failed + (counts.stalled ?? 0) + counts.stuckImporting + outages
  const queue = counts && counts.active + counts.importing + counts.failed + outages
  return (
    <>
      <nav className="section-tabs activity-nav" aria-label="Activity">
        <a href={activityPath} aria-current={tab === 'Queue' ? 'page' : undefined}>
          <ListVideo />
          Queue
          {!!queue && <span data-alert={!!alert}>{queue}</span>}
        </a>
        {user.isAdmin && (
          <a href="#/tools/imports" aria-current={tab === 'Imports' ? 'page' : undefined}>
            <FolderInput />
            Imports
            {!!counts?.unmatchedPending && <span>{counts.unmatchedPending}</span>}
          </a>
        )}
        <a href={historyPath} aria-current={tab === 'History' ? 'page' : undefined}>
          <History />
          History
        </a>
        <a href={reportsPath} aria-current={tab === 'Reports' ? 'page' : undefined}>
          <Flag />
          {user.isAdmin ? 'Reports' : 'My reports'}
          <OpenReports count={reports} />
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

function eta(s?: number) {
  if (!s || s < 0) return null
  if (s < 60) return s + 's'
  if (s < 3600) return Math.floor(s / 60) + 'm'
  return Math.floor(s / 3600) + 'h ' + Math.floor((s % 3600) / 60) + 'm'
}

function historyDetail(row: Entry) {
  const data = row.data
  if (row.eventType === 'grabbed' && typeof data?.indexer === 'string') return data.indexer
  if (row.eventType === 'import_completed' && typeof data?.filesImported === 'number')
    return data.filesImported + (data.filesImported === 1 ? ' file' : ' files')
}

function size(value?: string) {
  if (value == null || !Number.isFinite(Number(value)) || Number(value) < 0) return ''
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
const states: Record<string, [string, LucideIcon, string]> = {
  grabbed: ['Grabbed', ArrowDownToLine, 'accent'],
  queued: ['Queued', Clock3, 'dim'],
  downloading: ['Downloading', Download, 'transfer'],
  paused: ['Paused', Pause, 'amber'],
  importing: ['Importing', FolderInput, 'import'],
  completed: ['Completed', CircleCheck, 'green'],
  download_completed: ['Downloaded', CircleCheck, 'green'],
  import_completed: ['Imported', PackageCheck, 'green'],
  failed: ['Failed', CircleAlert, 'red'],
  download_failed: ['Download failed', CircleAlert, 'red'],
  import_failed: ['Import failed', CircleAlert, 'red'],
  deleted: ['Deleted', Trash2, 'dim'],
  renamed: ['Renamed', FilePen, 'dim'],
  stalled: ['Stalled', Clock3, 'amber'],
  retry: ['Not replaced', CircleAlert, 'amber'],
  stuck: ['Import stalled', Clock3, 'amber'],
  info: ['In library', CircleCheck, 'dim'],
  warning: ['Skipped', ArrowRight, 'amber'],
}
export function dayLabel(value?: string) {
  if (!value) return 'Earlier'
  const day = new Date(value),
    now = new Date()
  if (day.toDateString() === now.toDateString()) return 'Today'
  now.setDate(now.getDate() - 1)
  if (day.toDateString() === now.toDateString()) return 'Yesterday'
  return day.toLocaleDateString(undefined, {
    weekday: 'long',
    month: 'short',
    day: 'numeric',
    year: 'numeric',
  })
}
export function EntryRow({
  row,
  admin,
  scoped,
  manage,
  busy,
  archived,
  change,
  archive,
  search,
  replace,
  replacing,
  retries,
}: {
  row: Entry
  admin: boolean
  scoped: boolean
  manage: boolean
  busy: boolean
  archived: boolean
  change: (endpoint: string, method?: string) => Promise<void>
  archive: (ids: string[]) => void
  search: (item: { target?: Target; title: string }) => void
  replace?: (row: Entry) => void
  replacing?: boolean
  /** Pauses or resumes automatic retries of the row's title. */
  retries?: (row: Entry, title: string, pause: boolean) => void
}) {
  const scopeId = useId()
  const media = mediaTarget(row.media)
  const source = row.title || row.sourceTitle
  const title = media?.title || source || 'Library event'
  const status = row.eventType || row.status || ''
  const paused = status === 'paused'
  const active = paused || status === 'downloading' || status === 'queued'
  const canChange = manage && canControl(row)
  const failed = status === 'failed' || status.endsWith('_failed')
  const key = row.stuck
    ? 'stuck'
    : row.stalled
      ? 'stalled'
      : row.data?.retry
        ? 'retry'
    : status === 'failed' && (row.severity === 'info' || row.severity === 'warning')
      ? row.severity
      : status
  const [label, Icon, tone] = states[key] ?? [status.replaceAll('_', ' '), Clock3, 'dim']
  const fixable = !!replace && manage && !archived && canReplace(row)
  const looking = replacing || row.replacing
  const find = () => search({ title: media?.query || title, target: media?.target })
  const error =
    (row.stalled
      ? admin
        ? ['No progress for ' + duration(row.idleSeconds ?? 0) + '.', row.stallHint]
            .filter(Boolean)
            .join(' ')
        : 'This download is not moving. An administrator can try another release.'
      : row.errorMessage) ||
    (failed && typeof row.data?.error === 'string' ? row.data.error : null) ||
    (row.stuck
      ? 'No progress for over ten minutes.'
      : failed
        ? admin
          ? 'No failure reason was recorded.'
          : 'This download failed. An administrator can try another release.'
        : null)
  const date = active
    ? row.startedAt || row.createdAt
    : row.completedAt || row.updatedAt || row.createdAt
  const pct = Math.min(100, Math.max(0, Number(row.progress) || 0))
  const left = !paused && eta(row.eta)
  const detail = historyDetail(row)
  // Members never see release names.
  const release = admin && source && source !== title ? source : undefined
  // History repeats a title for every grab, so its release name is always visible.
  const inspect = release && !row.eventType
  const related = !scoped && historyFilter(row)
  const importIssue = row.stuck || status === 'import_failed'
  const output = admin && (failed || status === 'importing') && row.outputPath
  const stamp = date && (
    <time dateTime={date} title={formatDate(date, 'long')}>
      {row.eventType
        ? new Date(date).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })
        : (active ? (row.startedAt ? 'Started ' : 'Queued ') : '') + formatDate(date, 'relative')}
    </time>
  )
  return (
    <article className="activity-transfer" data-tone={tone} data-active={active}>
      {media ? (
        <a className="activity-art" href={media.href} aria-label={'Open ' + title} tabIndex={-1}>
          <CatalogCover section={media.target.section} src={transferCover(row)} />
        </a>
      ) : (
        <div className="activity-art" aria-hidden="true">
          <Download />
        </div>
      )}
      <div className="activity-main">
        <strong>{media ? <a href={media.href}>{title}</a> : title}</strong>
        {release && row.eventType && <p className="activity-release">{release}</p>}
        <div className="activity-meta">
          {stamp}
          {row.downloadClient && (
            <span>
              <Server />
              {row.downloadClient}
            </span>
          )}
          {row.quality && <b>{row.quality}</b>}
          {detail && <span>{detail}</span>}
          {row.size != null && <span>{size(row.size)}</span>}
          {related && (
            <a
              className="activity-related"
              href={historyPath + '?' + related}
              aria-label={'View history for ' + title}
            >
              <History /> {related.startsWith('q=') ? 'Find in history' : 'History'}
            </a>
          )}
          {(inspect || output) && (
            <details>
              <summary title={source}>
                <ChevronRight />
                {inspect ? 'Source' : 'Output path'}
              </summary>
              {inspect && <p>{source}</p>}
              {output && <p>{output}</p>}
            </details>
          )}
        </div>
        {error &&
          (error.length > 130 ? (
            <details className="activity-error">
              <summary>{error.slice(0, 120)}…</summary>
              <p>{error}</p>
            </details>
          ) : (
            <p className="activity-error">{error}</p>
          ))}
        {row.data?.replaces && (
          <p className="activity-outcome">
            {row.data.automatic ? 'Automatic retry. ' : ''}Replaces {row.data.replaces}:{' '}
            {row.data.reason}
          </p>
        )}
        {row.data?.retry && row.data.automatic && (
          <p className="activity-outcome">Automatic retry</p>
        )}
        {fixable && !looking && row.recovery?.message && (
          <p className="activity-outcome">{row.recovery.message}</p>
        )}
        {fixable && (
          <div className="activity-fix">
            <button
              className="activity-swap"
              disabled={busy || looking}
              aria-label={replaceLabel(row) + ' · ' + title}
              onClick={() => replace(row)}
            >
              <Repeat2 />
              {looking ? 'Looking for another…' : replaceLabel(row)}
            </button>
            {/* A stalled download still holds its place in the queue. */}
            {failed && (
              <button
                className="activity-find"
                disabled={busy || looking}
                aria-label={'Search again for ' + title}
                onClick={find}
              >
                Choose a release
              </button>
            )}
            {retries && row.retries?.paused === false && (
              <button
                className="activity-find"
                disabled={busy || looking}
                aria-label={'Pause retries · ' + title}
                aria-describedby={row.episodeId ? scopeId : undefined}
                onClick={() => retries(row, title, true)}
              >
                <TimerOff />
                Pause retries
              </button>
            )}
            {retries && row.retries?.paused === false && row.episodeId && (
              <small id={scopeId}>{otherEpisodes}</small>
            )}
          </div>
        )}
        {admin && importIssue && (
          <a className="activity-recovery" href="#/tools/imports">
            <FolderInput /> Inspect downloaded files <ArrowRight />
          </a>
        )}
      </div>
      {active && (
        <div className="activity-meter">
          <progress value={pct} max={100} aria-label={'Download progress for ' + title} />
          <b>{Math.round(pct)}%</b>
          {row.remaining != null && <span>{size(row.remaining)} left</span>}
          {left && (
            <span>
              <Clock3 />
              {left}
            </span>
          )}
        </div>
      )}
      <span className="activity-state">
        <Icon />
        {label}
      </span>
      <div className="activity-actions">
        {canChange && (
          <>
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
                  if (confirm('Cancel “' + title + '” and keep its files?'))
                    void change('queue/' + row.id, 'DELETE')
                }}
              >
                <X />
              </button>
            )}
          </>
        )}
        {manage && failed && !fixable && !archived && (media?.title || source) && (
          <button
            className="icon activity-replace"
            title="Find another release"
            aria-label={'Search again for ' + title}
            onClick={find}
          >
            <Search />
            <span>Find releases</span>
          </button>
        )}
        {manage && status === 'failed' && (
          <button
            className="icon"
            title={archived ? 'Restore' : 'Archive'}
            aria-label={(archived ? 'Restore ' : 'Archive ') + title}
            disabled={busy}
            onClick={() => archive([row.id])}
          >
            {archived ? <ArchiveRestore /> : <Archive />}
          </button>
        )}
      </div>
      {retries && manage && row.retries?.paused && (
        <div className="activity-retries">
          <TimerOff />
          <p>
            <strong>Automatic retries stay paused until you resume.</strong>{' '}
            {/* Sending one by hand does not end the pause. Name what this row offers for it. */}
            {failed
              ? 'You can still choose a release.'
              : 'You can still block this one and try another. That stops it in ' +
                (row.retries.running || 'the download client') +
                ', even if no other release is found.'}{' '}
            Paused{row.episodeId && episodeCode(row.media) && ' for ' + episodeCode(row.media)} by{' '}
            {row.retries.by}, {formatDate(row.retries.at, 'relative')}.
            {row.episodeId && ' ' + otherEpisodes}
            {/* Beside the sentence on blocking, this would sound as if that left it alone too. */}
            {failed && row.retries.running && ' ' + untouched(row.retries.running)}
          </p>
          <button
            disabled={busy}
            aria-label={'Resume retries · ' + title}
            onClick={() => retries(row, title, false)}
          >
            Resume retries
          </button>
        </div>
      )}
    </article>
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
          {selected ? 'Selected transfer' : 'Transfers'}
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
      {!selected && (entries.length > 1 || filtered || order) && (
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
  const tab = tabs.find((tab) => route.endsWith('/' + tab.toLowerCase())) ?? 'Queue'
  const history = tab === 'History',
    overview = tab === 'Queue'
  const query = new URLSearchParams(params)
  const scope = history ? historyScope(query) : undefined
  const selected = overview ? query.get('download') : null
  const fullQueue = overview && !selected
  const filter = eventFilters.find((f) => f.id === query.get('event')) ?? eventFilters[0]
  const severity =
    ['all', 'attention', 'routine', 'archived'].find((s) => s === query.get('severity')) ?? 'all'
  const archived = severity === 'archived' && tab === 'Failed'
  const term = history || tab === 'Failed' ? query.get('q')?.trim().slice(0, 120) || '' : ''
  const page = Math.max(1, Math.min(100000, Number.parseInt(query.get('page') ?? '', 10) || 1))
  function update(key: string, value: string) {
    const next = new URLSearchParams(query)
    if (key !== 'page') next.delete('page')
    if (value) next.set(key, value)
    else next.delete(key)
    location.hash = route + (next.size ? '?' + next : '')
  }
  const [busy, setBusy] = useState(false)
  // Two presses can both arrive before `busy` reaches the buttons.
  const working = useRef(false)
  /** The stalled download someone is asked about. */
  const [stopping, setStopping] = useState<Entry>()
  /** What the result offers to look for again. */
  const [again, setAgain] = useState<Entry>()
  const [notice, setNotice] = useState('')
  const [pendingSearch, setPendingSearch] = useState(false)
  useEffect(() => setPendingSearch(false), [term, tab])
  const [replacing, setReplacing] = useState('')
  const outcome = useRef<HTMLDivElement>(null)
  const [undo, setUndo] = useState<{ ids: string[]; restore: boolean } | { batch: string }>()
  const [result, setResult] = useState('')
  // The result leaves a pause behind that is now only listed in Automation.
  const [stillPaused, setStillPaused] = useState(false)
  const [progress, setProgress] = useState('')
  const stop = useRef(false)
  const [search, setSearch] = useState<{ target?: Target; title: string }>()
  useEffect(() => {
    setNotice('')
    setUndo(undefined)
    setResult('')
    setSearch(undefined)
    setStopping(undefined)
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
    refetchInterval: overview || tab === 'Importing' ? 10000 : false,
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
    if (working.current) return
    working.current = true
    setBusy(true)
    setAgain(undefined)
    setNotice('')
    setUndo(undefined)
    setResult('')
    setStillPaused(false)
    try {
      await work()
    } catch (e) {
      setNotice(e instanceof Error ? e.message : 'Could not update the queue.')
    } finally {
      setProgress('')
      await Promise.all(
        ['activity', 'activityCounts', 'activity-summary', 'dashboard-queue'].map((key) =>
          cache.invalidateQueries({ queryKey: [key, user.id] })
        )
      )
      working.current = false
      setBusy(false)
    }
  }
  function change(endpoint?: string, method = 'POST', body?: object) {
    return run(async () => {
      if (endpoint) await request(endpoint, body, undefined, method)
    })
  }
  /** The row as it is now. A download that left the lists is no longer stalled. */
  function latest(row: Entry): Entry {
    const listed = [...(rows.data?.data ?? []), ...(attention.data?.data ?? [])]
    return listed.find((r) => r.id === row.id) ?? { ...row, stalled: false }
  }
  function replace(row: Entry, asked = false) {
    if (!manage || working.current) return
    if (row.stalled && !asked) return setStopping(row)
    if (
      row.recovery?.outcome === 'unconfirmed' &&
      !confirm(
        'The last replacement may already be in your download client. Look again only if it is not there. Continue?'
      )
    )
      return
    setReplacing(row.id)
    void run(async () => {
      const reply = await request<{ message: string; outcome: string }>(
        'queue/' + row.id + '/replace',
        undefined,
        undefined,
        'POST'
      )
      setResult(reply.message + afterReplacing(reply.outcome, !!row.retries?.paused))
      // By now it failed, so it is not asked about again.
      if (reply.outcome === 'unavailable')
        setAgain({ ...row, status: 'failed', stalled: false, recovery: undefined })
    }).finally(() => {
      setReplacing('')
      // The row may be gone, so take the reader and the keyboard to what happened.
      requestAnimationFrame(() => outcome.current?.focus())
    })
  }
  function retries(row: Entry, title: string, pause: boolean) {
    const id = retryItem(row)
    if (!manage || !id) return
    void run(async () => {
      const reply = await request<PauseReply>(
        'automation/pauses/' + id,
        undefined,
        undefined,
        pause ? 'PUT' : 'DELETE'
      )
      void cache.invalidateQueries({ queryKey: ['retry-pauses', user.id] })
      setResult(pause ? pausedMessage(title, !!row.episodeId, reply) : resumedMessage(title))
    }).finally(() =>
      // The pressed button is replaced by its counterpart.
      requestAnimationFrame(() => outcome.current?.focus())
    )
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
    const shown = [...(rows.data?.data ?? []), ...(attention.data?.data ?? [])]
    const paused = !restore && shown.some((row) => ids.includes(row.id) && row.retries?.paused)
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
          (count < ids.length ? ' The queue changed. Check the refreshed list.' : '') +
          (paused ? ' Automatic retries stay paused.' : '')
      )
      setStillPaused(paused)
    }).finally(() => {
      // The row is gone. Lead the keyboard to where its retries can be resumed.
      if (paused) requestAnimationFrame(() => outcome.current?.focus())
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
      {...{ row, manage, busy, archived, change, archive, replace, retries }}
      replacing={replacing === row.id}
      admin={user.isAdmin}
      scoped={!!scope || (history && !!term && !mediaTarget(row.media))}
      search={setSearch}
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
  const stuck = imports.filter((i) => i.stuck)
  // Stalled transfers move up to what needs attention instead of showing twice.
  const stalled = fullQueue ? entries.filter((row) => row.stalled) : []
  const transfers = stalled.length ? entries.filter((row) => !row.stalled) : entries
  const moving = imports.filter((i) => !i.stuck)
  const issues =
    (stats?.failed ?? 0) +
    stalled.length +
    (stats?.stuckImporting ?? 0) +
    (stats?.unreachable?.length ?? 0)
  const groups = new Map<string, Entry[]>()
  if (history)
    for (const entry of entries) {
      const day = dayLabel(entry.createdAt)
      if (!groups.has(day)) groups.set(day, [])
      groups.get(day)!.push(entry)
    }
  const queueIcons = {
    Queue: Download,
    Importing: FolderInput,
    Failed: CircleAlert,
    Completed: CircleCheck,
  }
  const queueBadges = {
    Queue: stats?.active,
    Importing: stats?.importing,
    // Only failures that need a decision. Routine ones stay one select away.
    Failed: stats?.failed,
    Completed: undefined,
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
    if (tab === 'Importing') return 'No imports running'
    if (tab === 'Completed') return 'No completed downloads'
    if (term) return 'No matching failures'
    if (archived) return 'No archived failures'
    if (severity === 'attention') return 'No failures need attention'
    if (severity === 'routine') return 'No routine failures'
    return 'No failed downloads'
  }
  const refreshLabel = manage && !history ? 'Sync clients' : 'Refresh'
  const summaryItems = [
    ['grabbed', 'Grabbed', totals?.grabbed ?? 0, ArrowDownToLine],
    ['downloaded', 'Downloaded', totals?.download_completed ?? 0, Download],
    ['imported', 'Imported', totals?.import_completed ?? 0, PackageCheck],
    ['failures', 'Failed', failures, CircleAlert],
  ] as const
  return (
    <section className="activity-panel">
      <div className="activity-controls">
        <ActivityNavigation
          tab={history ? 'History' : 'Queue'}
          user={user}
          counts={stats}
          request={request}
        />
        <div className="activity-sync">
          {!history && rows.dataUpdatedAt > 0 && (
            <small>
              Updated{' '}
              {new Date(rows.dataUpdatedAt).toLocaleTimeString(undefined, {
                hour: '2-digit',
                minute: '2-digit',
                second: '2-digit',
              })}
            </small>
          )}
          <button
            disabled={busy}
            aria-label={refreshLabel}
            title={refreshLabel}
            onClick={() => change(manage && !history ? 'queue/refresh' : undefined)}
          >
            <RefreshCw className={busy ? 'activity-spin' : ''} />
            <span>{refreshLabel}</span>
          </button>
        </div>
      </div>
      {history ? (
        <>
          {scope ? (
            <div className="activity-heading activity-scope">
              <h2>
                {scope.label} history
                {focus && focusTitle && <a href={focus.href}>{focusTitle}</a>}
              </h2>
              <a href={historyPath}>
                <X /> Show all history
              </a>
            </div>
          ) : (
            <section className="activity-rollup">
              <h2>Last 7 days</h2>
              {summary.error ? (
                <p role="alert">Couldn’t load the seven-day summary.</p>
              ) : (
                <div>
                  {summaryItems.map(([id, label, count, Icon]) => (
                    <a
                      key={id}
                      href={
                        historyPath +
                        '?event=' +
                        id +
                        (term ? '&q=' + encodeURIComponent(term) : '')
                      }
                      aria-current={filter.id === id ? 'true' : undefined}
                      data-event={id}
                      title={'View all ' + label.toLowerCase() + ' events'}
                    >
                      <Icon />
                      <strong>{totals ? count.toLocaleString() : '—'}</strong>
                      <span>{label}</span>
                    </a>
                  ))}
                </div>
              )}
            </section>
          )}
          <div className="activity-controls">
            {searchForm}
            <select
              aria-label="Filter events"
              value={filter.id}
              onChange={(e) => update('event', e.target.value)}
            >
              {eventFilters.map((f) => (
                <option key={f.id} value={f.id}>
                  {f.label}
                </option>
              ))}
            </select>
          </div>
        </>
      ) : (
        <nav className="subtabs activity-switch" aria-label="Queue view">
          {queueViews.map((view) => {
            const Icon = queueIcons[view]
            return (
              <a key={view} href={queueHref(view)} aria-current={tab === view ? 'page' : undefined}>
                <Icon />
                {view === 'Queue' ? 'Overview' : view}
                {!!queueBadges[view] && (
                  <span data-alert={view === 'Failed' && !!stats?.failed}>{queueBadges[view]}</span>
                )}
              </a>
            )
          })}
        </nav>
      )}
      {error && (
        <p role="alert">
          {error}
          <button disabled={busy} onClick={() => change()}>
            Retry
          </button>
        </p>
      )}
      {(notice || progress || result) && (
        <div className="activity-heading" ref={outcome} tabIndex={-1}>
          <p role={notice ? 'alert' : 'status'}>{notice || progress || result}</p>
          {progress ? (
            <button
              onClick={() => {
                stop.current = true
              }}
            >
              Stop after this one
            </button>
          ) : (
            <div className="transfer-actions">
              {result && again && manage && (
                <button
                  className="activity-again"
                  disabled={busy}
                  aria-label={'Look again · ' + (mediaTarget(again.media)?.title || again.title)}
                  onClick={() => replace(latest(again))}
                >
                  Look again
                </button>
              )}
              {result && stillPaused && (
                <a className="activity-pauses" href={pausedRetriesPath}>
                  Paused retries <ArrowRight />
                </a>
              )}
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
          )}
        </div>
      )}
      {fullQueue && (
        <>
          {stats && issues > 0 && (
            <section className="activity-group">
              <div className="activity-heading">
                <h2>
                  <CircleAlert />
                  Needs attention <span>{issues}</span>
                </h2>
                {stats.failed > 0 && (
                  <a href={queueHref('Failed') + '?severity=attention'}>
                    All errors <ArrowRight />
                  </a>
                )}
              </div>
              <div className="activity-list">
                {stats.unreachable?.map((c) => (
                  <div key={c.name} className="activity-note" data-tone="red">
                    <WifiOff />
                    <div>
                      <strong>{c.name} unreachable</strong>
                      <p>{c.type}</p>
                    </div>
                    {user.isAdmin && <a href="#/tools/download-clients">Settings</a>}
                  </div>
                ))}
                {!!stats.failed && attention.data?.data.map(render)}
                {stalled.map(render)}
                {stuck.slice(0, 3).map(render)}
                {stats.stuckImporting > 3 || stats.stuckImporting > stuck.length ? (
                  <a className="activity-note" href={queueHref('Importing')}>
                    {stats.stuckImporting} stalled imports <ArrowRight />
                  </a>
                ) : null}
                {attention.isFetching && !attention.data && <p role="status">Checking errors…</p>}
              </div>
            </section>
          )}
          {user.isAdmin && !!stats?.unmatchedPending && (
            <a className="activity-note" href="#/tools/review">
              <FolderSearch />
              {stats.unmatchedPending} unmatched {stats.unmatchedPending === 1 ? 'file' : 'files'}{' '}
              to review <ArrowRight />
            </a>
          )}
        </>
      )}
      {overview && rows.data && (!!transfers.length || !!selected) && (
        <Transfers
          key={selected}
          entries={transfers}
          {...{ selected, manage, busy, batch, render }}
          admin={user.isAdmin}
        />
      )}
      {fullQueue && !!moving.length && (
        <section className="activity-group">
          <div className="activity-heading">
            <h2>Importing</h2>
            <a href={queueHref('Importing')}>
              View all ({stats?.importing}) <ArrowRight />
            </a>
          </div>
          <div className="activity-list">{moving.slice(0, 4).map(render)}</div>
        </section>
      )}
      {tab === 'Failed' && (
        <div className="activity-controls failure-controls">
          <select
            aria-label="Failure type"
            value={severity}
            onChange={(e) => update('severity', e.target.value)}
          >
            <option value="all">
              All failures ({stats ? (stats.failed + stats.failedRoutine).toLocaleString() : '…'})
            </option>
            <option value="attention">
              Needs attention ({stats?.failed.toLocaleString() ?? '…'})
            </option>
            <option value="routine">
              Routine ({stats?.failedRoutine.toLocaleString() ?? '…'})
            </option>
            <option value="archived">Archived ({stats?.archived.toLocaleString() ?? '…'})</option>
          </select>
          {searchForm}
          {manage && entries.length > 0 && (
            <button
              disabled={busy || pendingSearch}
              onClick={() => archive(entries.map((r) => r.id))}
            >
              {archived ? <ArchiveRestore /> : <Archive />}
              {archived ? 'Restore' : 'Archive'} {entries.length}
            </button>
          )}
          {manage &&
            (archived ? !!stats?.archived : severity !== 'attention' && !!stats?.failedRoutine) && (
              <button
                disabled={busy || pendingSearch}
                title={
                  archived
                    ? 'Restore every archived failure' + (term ? ' matching the search' : '')
                    : 'Archive every routine failure' +
                      (term ? ' matching the search' : '') +
                      ' on all pages'
                }
                onClick={() => archiveAll(archived)}
              >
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
      {fullQueue && !!stats?.failedRoutine && (
        <a className="activity-note" href={queueHref('Failed') + '?severity=routine'}>
          <Archive />
          <div>
            {stats.failedRoutine.toLocaleString()} routine{' '}
            {stats.failedRoutine === 1 ? 'failure' : 'failures'}
            <p>Skipped or already in the library</p>
          </div>
          <ArrowRight />
        </a>
      )}
      {idle && !!recent.data?.data.length && (
        <section className="activity-group">
          <div className="activity-heading">
            <h2>Recently completed</h2>
            <a href={queueHref('Completed')}>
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
      {stopping && (
        <StopDownload
          row={latest(stopping)}
          stop={() => {
            setStopping(undefined)
            replace(latest(stopping), true)
          }}
          close={() => setStopping(undefined)}
        />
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
      <summary>
        <SlidersHorizontal /> Requests and queue checks <ChevronRight />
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
