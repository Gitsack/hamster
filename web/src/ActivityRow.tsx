import { useId, useState, type ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import {
  Archive,
  ArchiveRestore,
  ArrowDownToLine,
  ArrowRight,
  ChevronDown,
  CircleAlert,
  CircleCheck,
  Clock3,
  Download,
  FilePen,
  FolderInput,
  FolderSearch,
  History,
  ListChecks,
  LoaderCircle,
  PackageCheck,
  Pause,
  Play,
  Repeat2,
  Search,
  Trash2,
  X,
  type LucideIcon,
} from 'lucide-react'
import type { Api } from './api'
import { CatalogCover } from './CatalogCover'
import { fileSize } from './ImportRows'
import { formatDate } from './formatDate'
import {
  canControl,
  canReplace,
  duration,
  historyFilter,
  importStep,
  mediaTarget,
  replaceLabel,
  transferCover,
  type Entry,
} from './queue'
import type { Target } from './types'

export const historyPath = '#/tools/activity/history'

function eta(s?: number) {
  if (!s || s < 0) return null
  if (s < 60) return s + 's'
  if (s < 3600) return Math.floor(s / 60) + 'm'
  return Math.floor(s / 3600) + 'h ' + Math.floor((s % 3600) / 60) + 'm'
}

const states: Record<string, [string, LucideIcon, string]> = {
  grabbed: ['Grabbed', ArrowDownToLine, 'accent'],
  queued: ['Queued', Clock3, 'dim'],
  downloading: ['Downloading', Download, 'transfer'],
  paused: ['Paused', Pause, 'amber'],
  importing: ['Downloaded', FolderInput, 'dim'],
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
  blocked: ['Not imported', CircleAlert, 'amber'],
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

export type ImportActions = {
  request: Api
  /** The download being copied right now, if any. */
  running: string
  start: (row: Entry, path?: string) => void
  dismiss: (row: Entry) => void
}

export type RowProps = {
  row: Entry
  admin: boolean
  /** The list already shows one title, so a link to its history adds nothing. */
  scoped?: boolean
  manage?: boolean
  busy?: boolean
  archived?: boolean
  change?: (endpoint: string, method?: string) => Promise<void>
  archive?: (ids: string[]) => void
  search?: (item: ReleaseSearch) => void
  replace?: (row: Entry) => void
  replacing?: boolean
  imports?: ImportActions
}

function reason(row: Entry, admin: boolean, failed: boolean) {
  if (row.stalled)
    return admin
      ? ['No progress for ' + duration(row.idleSeconds ?? 0) + '.', row.stallHint]
          .filter(Boolean)
          .join(' ')
      : 'This download is not moving. An administrator can try another release.'
  if (row.status === 'importing' && !row.eventType) {
    if (!admin) return 'Downloaded. It still has to be added to the library.'
    if (row.import?.message) return row.import.message
    return row.stuck ? 'Downloaded, but not in your library yet.' : 'Ready for your library.'
  }
  if (row.errorMessage) return row.errorMessage
  if (!failed) return
  if (typeof row.data?.error === 'string') return row.data.error
  return admin
    ? 'No failure reason was recorded.'
    : 'This download failed. An administrator can try another release.'
}

/** One line per download or event: what it is, what happened and the one next step. */
/** Which title, or which of its episodes, to choose a release for. */
export type ReleaseSearch = {
  target?: Target
  title: string
  episode?: { id: string; code: string }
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
  imports,
}: RowProps) {
  const [open, setOpen] = useState(false)
  const [picking, setPicking] = useState(false)
  const id = useId()
  const media = mediaTarget(row.media)
  const source = row.title || row.sourceTitle
  const title = media?.title || source || 'Library event'
  const status = row.eventType || row.status || ''
  const paused = status === 'paused'
  const active = paused || status === 'downloading' || status === 'queued'
  const failed = status === 'failed' || status.endsWith('_failed')
  const waiting = status === 'importing'
  const step = waiting ? importStep(row) : undefined
  const key = row.stalled
    ? 'stalled'
    : step?.blocked
      ? 'blocked'
      : row.data?.retry
        ? 'retry'
        : status === 'failed' && (row.severity === 'info' || row.severity === 'warning')
          ? row.severity
          : status
  const [label, Icon, tone] = states[key] ?? [status.replaceAll('_', ' '), Clock3, 'dim']
  const fixable = !!replace && !!manage && !archived && canReplace(row)
  const looking = replacing || row.replacing
  // The failed episode, not the first missing one of its show.
  const episodeId = row.episodeId || row.media?.episodeId
  const episode = episodeId && media?.code ? { id: episodeId, code: media.code } : undefined
  const find =
    search && (() => search({ title: media?.query || title, target: media?.target, episode }))
  const message = reason(row, admin, failed)
  const date = active
    ? row.startedAt || row.createdAt
    : row.completedAt || row.updatedAt || row.createdAt
  const pct = Math.min(100, Math.max(0, Number(row.progress) || 0))
  const left = !paused && eta(row.eta)
  // Members never see release names.
  const release = admin && source && source !== title ? source : undefined
  const related = !scoped && historyFilter(row)
  const copying = imports?.running === row.id
  const canImport = waiting && !!manage && !!imports
  const canFind = !!manage && failed && !!find && !archived && !!(media?.title || source)
  const output = admin && (failed || waiting) && row.outputPath
  const more = !!(release && !row.eventType) || !!output || canImport || canFind

  const facts: ReactNode[] = []
  if (date)
    facts.push(
      <time key="date" dateTime={date} title={formatDate(date, 'long')}>
        {row.eventType
          ? new Date(date).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })
          : formatDate(date, 'relative')}
      </time>
    )
  if (row.downloadClient) facts.push(<span key="client">{row.downloadClient}</span>)
  if (row.quality) facts.push(<span key="quality">{row.quality}</span>)
  if (row.eventType === 'grabbed' && typeof row.data?.indexer === 'string')
    facts.push(<span key="indexer">{row.data.indexer}</span>)
  if (row.eventType === 'import_completed' && typeof row.data?.filesImported === 'number')
    facts.push(
      <span key="files">
        {row.data.filesImported + (row.data.filesImported === 1 ? ' file' : ' files')}
      </span>
    )
  if (row.size != null && !active) facts.push(<span key="size">{fileSize(row.size)}</span>)

  return (
    <article
      className="activity-transfer"
      data-tone={tone}
      data-active={active}
      data-open={open || picking}
    >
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
        {/* History repeats a title for every grab, so its release name is always visible. */}
        {release && row.eventType && <p className="activity-release">{release}</p>}
        {message && <p className="activity-error">{message}</p>}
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
        {active ? (
          <div className="activity-meter">
            <progress value={pct} max={100} aria-label={'Download progress for ' + title} />
            <b>{Math.round(pct)}%</b>
            <div className="activity-meta">
              {row.remaining != null && <span>{fileSize(row.remaining)} left</span>}
              {left && <span>{left}</span>}
              {row.downloadClient && <span>{row.downloadClient}</span>}
            </div>
          </div>
        ) : (
          <div className="activity-meta">{facts}</div>
        )}
      </div>
      {/* A moving bar says "downloading" and a waiting download says so itself. */}
      {key !== 'downloading' && key !== 'importing' && (
        <span className="activity-state">
          <Icon />
          {label}
        </span>
      )}
      <div className="activity-actions">
        {canImport &&
          step &&
          (step.action === 'match' ? (
            <a className="activity-go" href={'#/tools/imports?match=' + row.id}>
              <ListChecks />
              Match files
            </a>
          ) : step.action === 'manual' ? (
            <a className="activity-go" href="#/tools/imports">
              <FolderSearch />
              Find file
            </a>
          ) : step.action === 'remove' ? (
            <button
              className="activity-go"
              disabled={busy}
              aria-label={'Remove from queue · ' + title}
              onClick={() => imports.dismiss(row)}
            >
              <X />
              Remove from queue
            </button>
          ) : step.action === 'choose' ? (
            <button
              className="activity-go"
              disabled={!!imports.running}
              aria-expanded={picking}
              aria-label={'Choose file · ' + title}
              onClick={() => setPicking(!picking)}
            >
              <ListChecks />
              Choose file
            </button>
          ) : (
            <button
              className="activity-go"
              disabled={!!imports.running}
              aria-label={'Import · ' + title}
              onClick={() => imports.start(row)}
            >
              {copying ? <LoaderCircle className="activity-spin" /> : <FolderInput />}
              {copying ? 'Importing…' : 'Import'}
            </button>
          ))}
        {fixable && (
          <button
            className="activity-go activity-swap"
            disabled={busy || looking}
            aria-label={replaceLabel(row) + ' · ' + title}
            onClick={() => replace(row)}
          >
            <Repeat2 />
            {looking ? 'Looking for another…' : replaceLabel(row)}
          </button>
        )}
        {manage && change && canControl(row) && (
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
                data-danger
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
        {manage && archive && status === 'failed' && (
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
        {more && (
          <button
            className="icon activity-more"
            title="Details"
            aria-label={'Details for ' + title}
            aria-expanded={open}
            aria-controls={id}
            onClick={() => setOpen(!open)}
          >
            <ChevronDown />
          </button>
        )}
        {related && !more && (
          <a
            className="icon"
            href={historyPath + '?' + related}
            title="History"
            aria-label={'View history for ' + title}
          >
            <History />
          </a>
        )}
      </div>
      {picking && canImport && (
        <FilePicker
          row={row}
          title={title}
          actions={imports}
          close={() => setPicking(false)}
        />
      )}
      {open && (
        <div className="activity-details" id={id}>
          {((release && !row.eventType) || output) && (
            <dl>
              {release && !row.eventType && (
                <>
                  <dt>Release</dt>
                  <dd>{release}</dd>
                </>
              )}
              {output && (
                <>
                  <dt>Files</dt>
                  <dd>{output}</dd>
                </>
              )}
            </dl>
          )}
          <div>
            {canFind && (
              <button
                disabled={busy || looking}
                aria-label={'Choose a release · ' + title}
                onClick={find}
              >
                <Search /> Choose a release
              </button>
            )}
            {canImport && step?.files && step.action !== 'choose' && !picking && (
              <button disabled={!!imports.running} onClick={() => setPicking(true)}>
                <ListChecks /> Choose file
              </button>
            )}
            {canImport && step?.action !== 'remove' && (
              <button disabled={busy || copying} onClick={() => imports.dismiss(row)}>
                <X /> Remove from queue
              </button>
            )}
            {related && (
              <a href={historyPath + '?' + related} aria-label={'View history for ' + title}>
                <History /> {related.startsWith('q=') ? 'Find in history' : 'History'}
              </a>
            )}
          </div>
        </div>
      )}
    </article>
  )
}

type Listed = { path: string; name: string; size: number; suggested: boolean }

/** Every media file of one download. The choice is the confirmation. */
function FilePicker({
  row,
  title,
  actions,
  close,
}: {
  row: Entry
  title: string
  actions: ImportActions
  close: () => void
}) {
  const [picked, setPicked] = useState('')
  const name = useId()
  const list = useQuery({
    queryKey: ['queue-files', row.id],
    queryFn: ({ signal }) =>
      actions.request<{ files: Listed[] }>('queue/' + row.id + '/files', undefined, signal),
    staleTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
  })
  const files = list.data?.files ?? []
  const suggested = files.filter((file) => file.suggested)
  const value = picked || (suggested.length === 1 ? suggested[0].path : '')
  return (
    <form
      className="activity-picker"
      onSubmit={(e) => {
        e.preventDefault()
        if (!value) return
        actions.start(row, value)
        close()
      }}
    >
      <fieldset>
        <legend>Which file is {title}?</legend>
        {list.isPending && <p role="status">Reading the download folder…</p>}
        {list.error && (
          <p role="alert">
            {list.error.message}{' '}
            <button type="button" onClick={() => void list.refetch()}>
              Retry
            </button>
          </p>
        )}
        {list.data && !files.length && <p>No supported media files in this download.</p>}
        {files.map((file) => (
          <label key={file.path}>
            <input
              type="radio"
              name={name}
              checked={value === file.path}
              onChange={() => setPicked(file.path)}
            />
            <span>{file.name}</span>
            <small>{fileSize(file.size)}</small>
          </label>
        ))}
      </fieldset>
      <div>
        <button type="button" onClick={close}>
          Cancel
        </button>
        <button className="primary" disabled={!value || !!actions.running}>
          Import file
        </button>
      </div>
    </form>
  )
}
