import BulkImport from './BulkImport'
import PackImport, { type FolderSelection } from './PackImport'
import { pageSize, scanSteps, withoutFile, type Report, type Scan } from './folderScan'
import { formatDate } from './formatDate'
import DownloadCleanup from './DownloadCleanup'
import { SyncAvailability } from './MediaFiles'
import { useEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { Api } from './api'
import { NewTitle, canAddTitle, newTitleKinds, type NewTitleChoice } from './NewTitle'
import { types, ImportRow, ImportEmpty, fileSize } from './ImportRows'
import {
  ArrowLeft,
  ArrowRight,
  Copy,
  RefreshCw,
  Link2,
  FolderSearch,
  FolderInput,
  FolderPlus,
  Download,
  FolderOpen,
  Search,
  Plus,
  Folder,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Square,
} from 'lucide-react'
import './imports.css'

type Preview = { token: string; title: string; destination: string; bytes: number }
type Track = { disc: number; number: number; title: string }
type Props = { request: Api; writable: boolean }

type Source = { relativePath: string; kind: string; rootId?: string; clientId?: string }
type Pending = {
  id: string
  title: string
  outputPath: string
  relativePath?: string
  albumId?: string
  bookId?: string
  tvShowId?: string
  downloadClient?: string
  mediaType?: string
  completedAt?: string
}
type Inventory = { entries: Source[]; importing: Pending[]; truncated: boolean; skipped: number }
export default function Imports({ request, writable }: Props) {
  // A warning elsewhere can lead straight to one folder.
  const [folder] = useState(
    () => new URLSearchParams(location.hash.split('?')[1]).get('folder') ?? ''
  )
  const [page, setPage] = useState(writable && folder ? 'Add a folder' : 'Scan a folder')
  const [source, setSource] = useState<Source>()
  // Kept here so that matching one file by hand does not lose the place in a long scan.
  const [scan, setScan] = useState<Scan>({ selected: '', kind: 'movie' })
  function choose(file: Source) {
    setSource(file)
    setPage('Choose a file')
  }
  return (
    <div className="import-board import-workspace">
      <div className="import-tabs" role="group" aria-label="Import source">
        {[
          'Scan a folder',
          'Downloads',
          'Browse client',
          ...(writable ? ['Choose a file', 'Add a folder'] : []),
        ].map((label, index) => {
          const Icon = [FolderSearch, Download, FolderOpen, FolderInput, FolderPlus][index]
          return (
            <button
              key={label}
              aria-pressed={page === label}
              onClick={() => {
                if (page === label && !source) return
                setSource(undefined)
                setPage(label)
              }}
            >
              <Icon />
              {label}
            </button>
          )
        })}
      </div>
      {page === 'Scan a folder' ? (
        <FolderScan
          request={request}
          writable={writable}
          choose={choose}
          scan={scan}
          setScan={setScan}
        />
      ) : page === 'Downloads' ? (
        <Downloads request={request} writable={writable} choose={choose} />
      ) : page === 'Browse client' ? (
        <BrowseClient request={request} writable={writable} choose={choose} />
      ) : page === 'Add a folder' ? (
        <BulkImport request={request} writable={writable} folder={folder} />
      ) : (
        writable && (
          <>
            {source?.rootId && scan.report && (
              <button className="import-back" onClick={() => setPage('Scan a folder')}>
                <ArrowLeft />
                Back to scan results
              </button>
            )}
            <ImportForm
              key={source?.relativePath}
              request={request}
              initial={source}
              scanned={!!source?.rootId}
              onLinked={
                source?.rootId
                  ? () => setScan((scan) => withoutFile(scan, source.relativePath))
                  : undefined
              }
            />
          </>
        )
      )}
      {writable && page === 'Scan a folder' && <SyncAvailability request={request} />}
    </div>
  )
}

type BrowseProps = Props & { choose: (item: Source) => void }
function suggestKind(path: string) {
  if (/\.(epub|pdf|mobi|azw3|cbz|cbr|cb7)$/i.test(path)) return 'book'
  if (/\.m4b$/i.test(path) || /audiobook|hörbuch|hoerbuch/i.test(path)) return 'audiobook'
  if (/\.(mp3|flac|m4a|aac|ogg|opus|wav)$/i.test(path)) return 'track'
  if (/s\d{1,3}e\d{1,4}/i.test(path)) return 'episode'
  return 'movie'
}

function BrowseClient({ request, writable, choose }: BrowseProps) {
  const [client, setClient] = useState('')
  const [path, setPath] = useState('')
  const clients = useQuery({
    queryKey: ['imports', 'clients'],
    queryFn: ({ signal }) =>
      request<{ id: string; name: string }[]>('downloadclients', undefined, signal),
  })
  const endpoint = 'downloadclients/' + client
  const folder = useQuery({
    queryKey: ['imports', 'client', client, path],
    enabled: !!client,
    queryFn: ({ signal }) =>
      request<{
        path: string
        parentPath?: string
        items: { path: string; name: string; size: number; isDirectory: boolean }[]
        truncated: boolean
      }>(endpoint + '/browse?path=' + encodeURIComponent(path), undefined, signal),
  })
  return (
    <section className="import-file">
      <div className="import-heading">
        <h2>Browse client folders</h2>
        <select
          aria-label="Download client"
          value={client}
          onChange={(event) => {
            setClient(event.target.value)
            setPath('')
          }}
        >
          <option value="" disabled>
            {clients.isPending
              ? 'Loading clients…'
              : clients.data?.length
                ? 'Choose a client…'
                : 'No configured clients'}
          </option>
          {clients.data?.map((row) => (
            <option key={row.id} value={row.id}>
              {row.name}
            </option>
          ))}
        </select>
      </div>
      {(clients.error || folder.error) && (
        <p role="alert">{(clients.error || folder.error)?.message}</p>
      )}
      {!client && <p>Choose a download client to browse folders and supported media files.</p>}
      {client && (
        <div className="import-toolbar">
          {folder.data?.parentPath && (
            <button onClick={() => setPath(folder.data?.parentPath || '')}>
              <ChevronUp />
              Up
            </button>
          )}
          <code>{folder.data?.path || path}</code>
          <button
            className="icon"
            aria-label="Refresh folder"
            onClick={() => void folder.refetch()}
            disabled={folder.isFetching}
          >
            <RefreshCw />
          </button>
        </div>
      )}
      {folder.isFetching && <p>Reading folder…</p>}
      {folder.data?.truncated && <p>Only part of this folder could be listed.</p>}
      {folder.data && !folder.data.items.length && (
        <ImportEmpty>No folders or supported files here.</ImportEmpty>
      )}
      {!!folder.data?.items.length && (
        <div className="import-list">
          {folder.data.items.map((row) =>
            row.isDirectory ? (
              <button className="import-directory" key={row.path} onClick={() => setPath(row.path)}>
                <Folder />
                {row.name}
                <ArrowRight />
              </button>
            ) : (
              <ImportRow
                key={row.path}
                title={row.name}
                kind={suggestKind(row.name)}
                meta={fileSize(row.size)}
                actions={
                  <>
                    <a
                      className="download"
                      href={
                        '/api/v1/' + endpoint + '/download?path=' + encodeURIComponent(row.path)
                      }
                      download
                      aria-label={'Download ' + row.name}
                    >
                      <Download />
                    </a>
                    {writable && (
                      <button
                        onClick={() =>
                          choose({
                            relativePath: row.path,
                            kind: suggestKind(row.name),
                            clientId: client,
                          })
                        }
                      >
                        Choose <ArrowRight />
                      </button>
                    )}
                  </>
                }
              />
            )
          )}
        </div>
      )}
    </section>
  )
}

function Downloads({ request, writable, choose }: BrowseProps) {
  const cache = useQueryClient()
  const [pack, setPack] = useState<FolderSelection>()
  const [selected, setSelected] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [message, setMessage] = useState('')
  const files = useQuery({
    queryKey: ['imports', 'downloads'],
    queryFn: ({ signal }) => request<Inventory>('files/browse-completed', undefined, signal),
    staleTime: 0,
    refetchOnWindowFocus: false,
  })
  async function run(id?: string) {
    setBusy(true)
    setError('')
    setMessage('')
    try {
      const response = await request<{ message: string }>(
        id ? 'queue/' + id + '/import' : 'queue/scan-completed',
        {}
      )
      setMessage(response.message)
      setSelected('')
      await files.refetch()
      void cache.invalidateQueries({ queryKey: ['library'] })
      void cache.invalidateQueries({ queryKey: ['imports', 'sources'] })
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  const [filter, setFilter] = useState('')
  const entries =
    files.data?.entries.filter((file) =>
      file.relativePath.toLowerCase().includes(filter.trim().toLowerCase())
    ) ?? []
  if (pack && writable)
    return (
      <PackImport
        request={request}
        initial={pack}
        folders={[
          ...new Set(
            files.data?.entries.flatMap((file) => {
              const i = file.relativePath.lastIndexOf('/')
              return i > 0 ? [file.relativePath.slice(0, i)] : []
            }) ?? []
          ),
        ]}
        close={() => setPack(undefined)}
      />
    )
  return (
    <section className="import-file">
      <fieldset disabled={busy || files.isFetching}>
        <div className="import-heading">
          <h2>Completed downloads</h2>
          <div className="import-buttons">
            <button
              onClick={() => void files.refetch()}
              className="icon"
              type="button"
              aria-label="Refresh files"
            >
              <RefreshCw />
            </button>
            {writable && (
              <button type="button" onClick={() => setPack({})}>
                <FolderSearch />
                Match folder
              </button>
            )}
            {writable && (
              <button type="button" onClick={() => void run()}>
                <Search />
                Check clients
              </button>
            )}
          </div>
        </div>
        {(busy || files.isFetching) && <p>Checking downloads…</p>}
        {(error || files.error) && <p role="alert">{error || files.error?.message}</p>}
        {message && <p role="status">{message}</p>}
        {files.data && (
          <>
            <strong>Awaiting import · {files.data.importing.length}</strong>
            {files.data.importing.length ? (
              <div className="import-list">
                {files.data.importing.map((row) => (
                  <ImportRow
                    key={row.id}
                    title={row.title}
                    kind={row.mediaType}
                    path={row.outputPath}
                    meta={
                      <>
                        <span>{row.downloadClient}</span>
                        {row.completedAt && <span>{formatDate(row.completedAt, 'long')}</span>}
                      </>
                    }
                    actions={
                      writable &&
                      selected !== row.id && (
                        <>
                          {row.relativePath &&
                            !/\.(mp4|m4v|mkv|webm|avi|mov|wmv|ts|m2ts|mpg|mpeg|mp3|flac|m4a|m4b|aac|ogg|opus|wav|epub|pdf|mobi|azw3|cbz|cbr|cb7)$/i.test(
                              row.relativePath
                            ) &&
                            (row.mediaType === 'tv' ||
                              row.mediaType === 'music' ||
                              row.mediaType === 'audiobooks' ||
                              row.mediaType === 'books' ||
                              row.albumId ||
                              row.tvShowId) && (
                              <button
                                onClick={() =>
                                  setPack({
                                    folder: row.relativePath?.replace(/\/+$/, ''),
                                    kind:
                                      row.mediaType === 'audiobooks'
                                        ? 'audiobook'
                                        : row.mediaType === 'books'
                                          ? 'book'
                                          : row.albumId || row.mediaType === 'music'
                                            ? 'track'
                                            : 'episode',
                                    collection:
                                      row.mediaType === 'audiobooks'
                                        ? row.bookId
                                        : row.albumId || row.tvShowId,
                                  })
                                }
                              >
                                Match folder
                              </button>
                            )}
                          <button onClick={() => setSelected(row.id)}>
                            Review <ArrowRight />
                          </button>
                        </>
                      )
                    }
                  >
                    {selected === row.id && writable && (
                      <div className="import-plan">
                        <small>
                          Copy this file only if it matches its library entry exactly. For folders
                          or uncertain matches, choose a file manually.
                        </small>
                        <div className="import-actions">
                          <button onClick={() => setSelected('')}>Cancel</button>
                          <button className="primary" onClick={() => void run(row.id)}>
                            Confirm import
                          </button>
                        </div>
                      </div>
                    )}
                  </ImportRow>
                ))}
              </div>
            ) : (
              <ImportEmpty>No tracked downloads waiting for import.</ImportEmpty>
            )}
            <div className="import-heading">
              <strong>Other media files · {files.data.entries.length}</strong>
              {!!files.data.entries.length && (
                <input
                  type="search"
                  aria-label="Filter downloads"
                  placeholder="Filter files…"
                  value={filter}
                  onChange={(event) => setFilter(event.target.value)}
                />
              )}
            </div>
            {(files.data.truncated || files.data.skipped > 0) && (
              <small>Partial folder results. {files.data.skipped} entries could not be read.</small>
            )}
            {entries.length ? (
              <>
                <small>
                  Check that transfers have finished before importing. Originals stay in place.
                </small>
                <div className="import-list">
                  {entries.map((item) => (
                    <ImportRow
                      key={item.relativePath}
                      kind={item.kind}
                      path={item.relativePath}
                      actions={
                        writable && (
                          <button onClick={() => choose(item)}>
                            Choose <ArrowRight />
                          </button>
                        )
                      }
                    />
                  ))}
                </div>
              </>
            ) : (
              <ImportEmpty>
                {filter ? 'No files match your search.' : 'No other files in the download folder.'}
              </ImportEmpty>
            )}
          </>
        )}
      </fieldset>
      {writable && <DownloadCleanup request={request} refresh={() => void files.refetch()} />}
    </section>
  )
}

type Folder = { id: string; name: string; media: string | null }
function FolderScan({
  request,
  writable,
  choose: manual,
  scan: state,
  setScan,
}: BrowseProps & { scan: Scan; setScan: Dispatch<SetStateAction<Scan>> }) {
  const { selected, kind, report } = state
  const cache = useQueryClient()
  const roots = useQuery({
    queryKey: ['imports', 'roots'],
    queryFn: ({ signal }) => request<Folder[]>('imports/roots', undefined, signal),
  })
  const [error, setError] = useState('')
  // A long list needs its errors beside the file, or beside "Continue scanning".
  const [errorAt, setErrorAt] = useState('')
  const [success, setSuccess] = useState('')
  const [busy, setBusy] = useState(false)
  const [review, setReview] = useState<Preview & { path: string }>()
  // Scan remaining leaves the page usable. Anything else the user starts ends it.
  const [auto, setAuto] = useState<'' | 'running' | 'stopping'>('')
  const job = useRef<AbortController>(undefined)
  const stopping = useRef(false)
  const giveUp = useRef(0)
  useEffect(
    () => () => {
      clearTimeout(giveUp.current)
      job.current?.abort()
    },
    []
  )
  const list = useRef<HTMLDivElement>(null)
  const [jump, setJump] = useState<{ row: number }>()
  useEffect(() => {
    if (jump) list.current?.children[jump.row]?.scrollIntoView()
  }, [jump])
  const filter = state.filter ?? ''
  const files = useMemo(() => {
    const words = filter.trim().toLowerCase()
    const all = report?.files ?? []
    return words ? all.filter((file) => file.path.toLowerCase().includes(words)) : all
  }, [report, filter])
  // Only one page is in the document, however long the scan gets.
  const pages = Math.max(1, Math.ceil(files.length / pageSize))
  const page = Math.min(state.page ?? 0, pages - 1)
  function turn(page: number) {
    setScan((scan) => ({ ...scan, page }))
    setJump({ row: 0 })
  }
  const scanStatus = useQuery({
    queryKey: ['imports', 'scan-status', selected],
    enabled: !!selected,
    queryFn: ({ signal }) =>
      request<{
        status: string
        isScanning: boolean
        summary?: Record<string, { unregistered: number; truncated: boolean }>
      }>('rootfolders/' + selected + '/scan-status', undefined, signal),
    refetchInterval: (query) => (query.state.data?.isScanning ? 1500 : false),
    staleTime: 0,
  })
  const stats = scanStatus.data?.summary?.[types.find((item) => item[0] === kind)?.[1] ?? '']
  function background(all: boolean) {
    reset({ selected, kind })
    void run(async () => {
      const started = await request<{ message: string }>(
        all ? 'rootfolders/scan-all' : 'rootfolders/' + selected + '/scan',
        {}
      )
      setSuccess(started.message + ' Select a folder to review its status.')
      void cache.invalidateQueries({ queryKey: ['imports', 'scan-status'] })
    })
  }
  const folder = roots.data?.find((row) => row.id === selected)
  // The last step failed, so the scan has not seen the whole folder.
  const failed = !!error && errorAt === 'continue'
  function halt() {
    clearTimeout(giveUp.current)
    job.current?.abort()
    job.current = undefined
    setAuto('')
  }
  function reset(next: Scan) {
    halt()
    setScan(next)
    setError('')
    setSuccess('')
    setReview(undefined)
  }
  async function run(work: () => Promise<void>, at = '') {
    setError('')
    setErrorAt(at)
    setSuccess('')
    setBusy(true)
    try {
      await work()
    } catch (e) {
      setError((e as Error).message)
      setReview(undefined)
    } finally {
      setBusy(false)
    }
  }
  /** One bounded step, or with `all` one after another until the end or Stop. */
  async function walk(from?: Report, all = false) {
    if (from) halt()
    else reset({ selected, kind })
    const controller = new AbortController()
    const { signal } = controller
    job.current = controller
    stopping.current = false
    setError('')
    setErrorAt(from ? 'continue' : '')
    setSuccess('')
    if (all) {
      setAuto('running')
      setScan((scan) => ({ ...scan, paused: true }))
    } else setBusy(true)
    try {
      await scanSteps(
        from,
        (after) =>
          request<Report>(
            'imports/candidates?rootId=' +
              selected +
              '&kind=' +
              kind +
              (after ? '&after=' + encodeURIComponent(after) : ''),
            undefined,
            signal
          ),
        (report) => {
          if (signal.aborted) return false
          const row = from?.files.length ?? 0
          // A manual step turns to its first new file. Scan remaining leaves the page alone.
          const show = !all && !!from && !filter && report.files.length > row
          setScan((scan) => ({
            ...scan,
            report,
            steps: (scan.steps ?? 0) + 1,
            page: show ? Math.floor(row / pageSize) : scan.page,
          }))
          if (show) setJump({ row: row % pageSize })
          return all && !stopping.current
        }
      )
    } catch (e) {
      // fetch reports a lost connection as a TypeError with a different text per browser.
      const offline = e instanceof TypeError
      if (!signal.aborted)
        setError(
          offline
            ? 'Hamster could not be reached. Check your connection, then try again. Files found so far are kept.'
            : (e as Error).message
        )
    } finally {
      if (job.current === controller) {
        clearTimeout(giveUp.current)
        job.current = undefined
        setAuto('')
        setBusy(false)
      }
    }
  }
  function choose(path: string, targetId: string) {
    halt()
    void run(async () => {
      const plan = await request<Preview>('imports/preview', {
        source: path,
        kind,
        targetId,
        rootId: selected,
        linkInPlace: true,
      })
      setReview({ ...plan, path })
    }, path)
  }
  function confirm() {
    if (!review || !report) return
    void run(async () => {
      await request('imports/confirm', { token: review.token })
      setScan((scan) => withoutFile(scan, review.path))
      setSuccess('Linked ' + review.title + '. Scan again to refresh suggestions.')
      setReview(undefined)
      void cache.invalidateQueries({ queryKey: ['library'] })
      void cache.invalidateQueries({ queryKey: ['imports', 'targets'] })
    }, review.path)
  }
  return (
    <section className="import-file">
      <h2>Find existing files</h2>
      <p>
        Compare a library folder with your catalog. Scanning leaves files and records unchanged.
      </p>
      <fieldset disabled={busy}>
        <div className="import-scan">
          <label>
            Library folder
            <select
              aria-label="Registered folder"
              value={selected}
              onChange={(e) => {
                const media = roots.data?.find((row) => row.id === e.target.value)?.media
                reset({
                  selected: e.target.value,
                  kind: types.find((row) => row[1] === media)?.[0] ?? 'movie',
                })
              }}
            >
              <option value="" disabled>
                {roots.isFetching
                  ? 'Loading folders…'
                  : roots.data?.length
                    ? 'Choose a folder…'
                    : 'No configured folders'}
              </option>
              {roots.data?.map((row) => (
                <option key={row.id} value={row.id}>
                  {row.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            Media type
            <select
              aria-label="Scan for"
              disabled={!!folder?.media}
              value={kind}
              onChange={(e) => reset({ selected, kind: e.target.value })}
            >
              {types.map(([key, , label]) => (
                <option value={key} key={key}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          <button className="primary" disabled={!folder} onClick={() => void walk()}>
            <FolderSearch />
            {busy ? 'Working…' : 'Scan folder'}
          </button>
        </div>
        {roots.data?.length === 0 && (
          <p>
            Set up a library folder in <a href="#/tools/media">Media settings</a> to start scanning.
          </p>
        )}
        {writable && (
          <div className="import-background">
            <button
              disabled={!folder || scanStatus.data?.isScanning}
              onClick={() => background(false)}
            >
              Check in background
            </button>
            <button
              disabled={!roots.data?.length || scanStatus.data?.isScanning}
              onClick={() => background(true)}
            >
              Check all folders
            </button>
          </div>
        )}
        {scanStatus.data && scanStatus.data.status !== 'idle' && (
          <small>
            Background scan · {scanStatus.data.status}
            {stats && (
              <>
                {' '}
                · {stats.unregistered} unregistered{stats.truncated ? ' (partial)' : ''}
              </>
            )}
          </small>
        )}
        {!writable && <small>Read only. Enable database writes to link a match.</small>}
        {((error && !errorAt) || roots.error || scanStatus.error) && (
          <p role="alert">
            {(!errorAt && error) || roots.error?.message || scanStatus.error?.message}
          </p>
        )}
        {success && <p role="status">{success}</p>}
        {report && (
          <>
            <div className="import-summary" role={auto ? undefined : 'status'}>
              <span>
                <strong>{report.files.length}</strong> unregistered
              </span>
              <span>
                <strong>{report.registered}</strong> registered
              </span>
              <span>
                <strong>{report.skipped}</strong> skipped
              </span>
            </div>
            {report.tooDeep && (
              <small>
                Folders nested more than 12 levels deep are not scanned.
                {writable && ' Link their files with Choose a file.'}
              </small>
            )}
            {!!report.skipped && (
              <div className="import-skipped">
                <strong>
                  {report.skipped === 1
                    ? '1 entry could not be read. Files may be missing here.'
                    : report.skipped.toLocaleString('en') +
                      ' entries could not be read. Files may be missing here.'}
                </strong>
                {!!report.unreadable?.length && (
                  <ul>
                    {report.unreadable.map((path, i) => (
                      <li key={i}>
                        <code>{path}</code>
                      </li>
                    ))}
                    {report.skipped > report.unreadable.length && <li>and more</li>}
                  </ul>
                )}
                <small>
                  Check that they still exist, have valid names and can be read by Hamster. Then
                  scan the folder again.
                </small>
              </div>
            )}
            {report.targetsLimited && (
              <small>
                Suggestions cover only the first 2,000 missing entries.
                {writable && ' Use Match manually for the others.'}
              </small>
            )}
            {!report.files.length && (
              <ImportEmpty>
                {report.next
                  ? 'No unregistered files so far.'
                  : report.registered
                    ? 'No unregistered files found.'
                    : 'No files found. If this folder should have some, check that its storage is connected.'}
              </ImportEmpty>
            )}
            {report.files.length > pageSize && (
              <input
                type="search"
                aria-label="Filter scan results"
                placeholder="Filter files…"
                value={filter}
                onChange={(e) => setScan({ ...state, filter: e.target.value, page: 0 })}
              />
            )}
            {!!report.files.length && !files.length && (
              <ImportEmpty>No files match your search.</ImportEmpty>
            )}
            {!!files.length && (
              <div className="import-list" ref={list}>
                {files.slice(page * pageSize, (page + 1) * pageSize).map((file) => (
                  <ImportRow
                    key={file.path}
                    path={file.path}
                    kind={kind}
                    actions={
                      writable &&
                      !review && (
                        <button
                          onClick={() =>
                            manual({ relativePath: file.path, kind, rootId: selected })
                          }
                        >
                          Match manually
                        </button>
                      )
                    }
                  >
                    <div className="import-match">
                      {error && errorAt === file.path && <span role="alert">{error}</span>}
                      {review?.path === file.path ? (
                        <div className="import-plan">
                          <strong>{review.title}</strong>
                          <code>{review.destination}</code>
                          <small>{fileSize(review.bytes)} · Only the catalog will change.</small>
                          <div className="import-actions">
                            <button onClick={() => setReview(undefined)}>Cancel</button>
                            <button className="primary" onClick={confirm}>
                              <Link2 />
                              Confirm link
                            </button>
                          </div>
                        </div>
                      ) : file.matches.length ? (
                        file.matches.map((item) => (
                          <div key={item.id}>
                            <span>{item.label}</span>
                            {writable && (
                              <button
                                disabled={!!review}
                                onClick={() => choose(file.path, item.id)}
                              >
                                Review <ArrowRight />
                              </button>
                            )}
                          </div>
                        ))
                      ) : (
                        <small>
                          No suggested matches.
                          {writable &&
                            canAddTitle(kind) &&
                            ' Match manually to add a title you do not have yet.'}
                        </small>
                      )}
                    </div>
                  </ImportRow>
                ))}
              </div>
            )}
            {pages > 1 && (
              <div className="import-pages">
                <button disabled={!page} onClick={() => turn(page - 1)}>
                  <ChevronLeft />
                  Previous
                </button>
                <span>
                  Page {page + 1} of {pages}
                </span>
                <button disabled={page + 1 >= pages} onClick={() => turn(page + 1)}>
                  Next
                  <ChevronRight />
                </button>
              </div>
            )}
            <div className="import-more" data-open={!!report.next}>
              <p role="status">
                {auto === 'stopping'
                  ? 'Stopping…'
                  : auto
                    ? 'Scanning the rest of this folder…'
                    : !report.next
                      ? report.skipped
                        ? 'End of folder, but not everything could be read.'
                        : 'End of folder. Scan again to pick up files added since.'
                      : failed
                        ? 'Scan incomplete. Files may be missing from this list.'
                        : state.paused
                          ? 'Scan paused.'
                          : 'More of this folder is left to scan.'}
              </p>
              {report.next && (
                <>
                  {auto && <progress aria-label="Folder scan" />}
                  <small>
                    {(report.files.length + report.registered).toLocaleString('en')} files checked
                    in {state.steps} {state.steps === 1 ? 'step' : 'steps'}, up to{' '}
                    <code>{report.next}</code>
                  </small>
                  {failed && <span role="alert">{error}</span>}
                  <div className="import-buttons">
                    {/* The same button, so it keeps the focus. */}
                    <button
                      disabled={!!review || auto === 'stopping'}
                      onClick={() => {
                        if (!auto) return void walk(report, true)
                        stopping.current = true
                        setAuto('stopping')
                        // Slow storage: drop the step. Resume asks for it again.
                        giveUp.current = window.setTimeout(halt, 1000)
                      }}
                    >
                      {auto ? <Square /> : <FolderSearch />}
                      {auto ? 'Stop' : state.paused ? 'Resume scan' : 'Scan remaining'}
                    </button>
                    {!auto && (
                      <button disabled={!!review} onClick={() => void walk(report)}>
                        {busy ? 'Working…' : 'Continue scanning'}
                      </button>
                    )}
                    {!auto && failed && (
                      <button disabled={!!review} onClick={() => void walk()}>
                        Scan again from the start
                      </button>
                    )}
                  </div>
                </>
              )}
            </div>
          </>
        )}
      </fieldset>
    </section>
  )
}

export function ImportForm({
  request,
  initial,
  onLinked,
  scanned,
}: {
  /** Opened from the results of a folder scan. */
  scanned?: boolean
  request: Api
  initial?: Source
  /** Called with a summary once the file is linked. */
  onLinked?: (message: string) => void
}) {
  const locked = !!(initial?.rootId || initial?.clientId)
  const cache = useQueryClient()
  const [linkInPlace, setLink] = useState(!!initial?.rootId)
  const [kind, setKind] = useState(initial?.kind ?? 'movie')
  const [source, setSource] = useState(initial?.relativePath ?? '')
  const [query, setQuery] = useState('')
  const [target, setTarget] = useState('')
  const [preview, setPreview] = useState<Preview>()
  const [adding, setAdding] = useState(false)
  const [fresh, setFresh] = useState<NewTitleChoice>()
  const [tracks, setTracks] = useState<Track[]>([])
  const [track, setTrack] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [done, setDone] = useState('')
  const sources = useQuery({
    queryKey: ['imports', 'sources'],
    enabled: !linkInPlace && !locked,
    queryFn: ({ signal }) =>
      request<{ title: string; path: string }[]>('imports/sources', undefined, signal),
  })
  // A title can only be added together with a file that is already in the library folder.
  const newTitle = adding && linkInPlace && canAddTitle(kind)
  const targets = useQuery({
    queryKey: ['imports', 'targets', kind, query],
    queryFn: ({ signal }) =>
      request<{ id: string; label: string; root: string }[]>(
        'imports/targets?kind=' + kind + '&q=' + encodeURIComponent(query),
        undefined,
        signal
      ),
  })
  function reset() {
    setPreview(undefined)
    setTracks([])
    setTrack('')
    setError('')
    setDone('')
  }
  function stopAdding() {
    reset()
    setAdding(false)
    setFresh(undefined)
  }
  async function submit() {
    setError('')
    setDone('')
    setBusy(true)
    try {
      if (preview && newTitle && fresh) {
        const chosen = tracks[Number(track)]
        const linked = await request<{ title: string }>('imports/new-title/confirm', {
          token: preview.token,
          disc: chosen?.disc,
          number: chosen?.number,
        })
        stopAdding()
        if (!locked) setSource('')
        const message =
          'Added ' +
          linked.title +
          ' and linked its file in place. Nothing will be downloaded for this ' +
          newTitleKinds[kind].one +
          '.'
        setDone(message)
        void cache.invalidateQueries()
        onLinked?.(message)
      } else if (newTitle && fresh) {
        const plan = await request<Preview & { tracks: Track[] }>('imports/new-title/preview', {
          ...fresh,
          kind,
          source,
        })
        setTracks(plan.tracks)
        setTrack('')
        setPreview({ ...plan, title: plan.title ?? fresh.title })
      } else if (preview) {
        await request('imports/confirm', { token: preview.token })
        const message = linkInPlace
          ? 'Linked ' + preview.title + ' in place.'
          : 'Copied ' + preview.title + ' to your library.'
        setDone(message)
        setPreview(undefined)
        setTarget('')
        if (!locked) setSource('')
        void cache.invalidateQueries()
        onLinked?.(message)
      } else {
        setPreview(
          initial?.clientId
            ? await request<Preview>('downloadclients/' + initial.clientId + '/import', {
                path: source,
                kind,
                targetId: target,
              })
            : await request<Preview>('imports/preview', {
                source,
                kind,
                targetId: target,
                linkInPlace,
                rootId: initial?.rootId,
              })
        )
      }
    } catch (e) {
      setError((e as Error).message)
      setPreview(undefined)
    } finally {
      setBusy(false)
    }
  }
  const problem =
    error ||
    (!linkInPlace && !locked && sources.error?.message) ||
    (!newTitle && targets.error?.message)
  const ready = newTitle ? fresh && (!preview || !tracks.length || track) : target
  if (locked && done) return <p role="status">{done}</p>
  return (
    <form
      className="import-file"
      onSubmit={(e) => {
        e.preventDefault()
        void submit()
      }}
    >
      <h2>{locked && linkInPlace ? 'Match a library file' : 'Import a file'}</h2>
      <p>
        {onLinked && !scanned
          ? 'Confirming links the file in place and moves this record to Matched.'
          : linkInPlace
            ? 'Register an existing file in its current folder. Only the database changes.'
            : 'Copy a finished download to an existing library entry. The original stays in place.'}
      </p>
      <fieldset disabled={busy}>
        {!locked && (
          <div className="import-heading">
            <div className="import-mode">
              {[false, true].map((link) => (
                <button
                  type="button"
                  key={String(link)}
                  aria-pressed={link === linkInPlace}
                  onClick={() => {
                    stopAdding()
                    setLink(link)
                    setSource('')
                  }}
                >
                  {link ? <Link2 /> : <Copy />}
                  {link ? 'Link in place' : 'Copy download'}
                </button>
              ))}
            </div>
            {!linkInPlace && (
              <button
                type="button"
                aria-label="Refresh downloads"
                onClick={() => void sources.refetch()}
              >
                <RefreshCw />
              </button>
            )}
          </div>
        )}
        {!locked && !linkInPlace && !!sources.data?.length && (
          <select
            aria-label="Ready downloads"
            value=""
            onChange={(e) => {
              reset()
              setSource(e.target.value)
            }}
          >
            <option value="" disabled>
              Choose a finished download…
            </option>
            {sources.data.map((item, i) => (
              <option value={item.path} key={i}>
                {item.title} · {item.path}
              </option>
            ))}
          </select>
        )}
        {locked ? (
          <code>{source}</code>
        ) : (
          <label>
            {linkInPlace
              ? 'File path relative to the selected library folder'
              : 'File path inside the downloads folder'}
            <input
              required
              value={source}
              placeholder="Silver River (2022)/Silver River.mkv"
              onChange={(e) => {
                reset()
                setSource(e.target.value)
              }}
            />
          </label>
        )}
        <strong>{newTitle ? 'New title' : 'Library entry'}</strong>
        <div className={newTitle ? undefined : 'import-filters'}>
          <select
            aria-label="Media type"
            value={kind}
            onChange={(e) => {
              reset()
              setFresh(undefined)
              setKind(e.target.value)
              setTarget('')
              setQuery('')
            }}
          >
            <option value="movie">Movies</option>
            <option value="episode">TV episodes</option>
            <option value="track">Tracks</option>
            <option value="book">Books</option>
          </select>
          {!newTitle && (
            <input
              type="search"
              aria-label="Search library entries"
              placeholder="Find a title…"
              value={query}
              onChange={(e) => {
                reset()
                setTarget('')
                setQuery(e.target.value)
              }}
            />
          )}
        </div>
        {newTitle ? (
          <NewTitle
            key={kind}
            request={request}
            kind={kind}
            source={source}
            rootId={initial?.rootId}
            onChange={(choice) => {
              reset()
              setFresh(choice)
            }}
            onExisting={(title) => {
              stopAdding()
              setTarget('')
              setQuery(title)
            }}
          />
        ) : (
          <>
            <select
              aria-label="Destination library entry"
              required
              value={target}
              onChange={(e) => {
                reset()
                setTarget(e.target.value)
              }}
            >
              <option value="" disabled>
                {targets.isFetching
                  ? 'Searching…'
                  : targets.data?.length
                    ? 'Choose a matching entry…'
                    : 'No matching entries'}
              </option>
              {targets.data?.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
            {linkInPlace && target && (
              <code>{targets.data?.find((row) => row.id === target)?.root}</code>
            )}
            <small>
              Only entries with a configured folder and no attached file appear. Search to narrow the
              first 50 results.
            </small>
          </>
        )}
        {linkInPlace && canAddTitle(kind) && (
          <button
            type="button"
            className="import-add-title"
            onClick={() => {
              if (adding) return stopAdding()
              reset()
              setTarget('')
              setAdding(true)
            }}
          >
            {adding ? <Search /> : <Plus />}
            {adding ? 'Choose a library entry instead' : 'Not in your library yet? Add the ' + newTitleKinds[kind].one + ' and link this file'}
          </button>
        )}
        {preview && (
          <div className="import-plan">
            <strong>{preview.title}</strong>
            <span>{fileSize(preview.bytes)}</span>
            <code>{preview.destination}</code>
            {newTitle && !!tracks.length && (
              <select
                aria-label="Track in this file"
                required
                value={track}
                onChange={(e) => setTrack(e.target.value)}
              >
                <option value="" disabled>
                  Choose the track in this file…
                </option>
                {tracks.map((item, i) => (
                  <option key={i} value={i}>
                    {(tracks.some((row) => row.disc !== tracks[0].disc) ? item.disc + '.' : '') +
                      item.number +
                      ' · ' +
                      item.title}
                  </option>
                ))}
              </select>
            )}
            {newTitle && (
              <span>
                {kind === 'movie'
                  ? 'The movie is added without a request and not followed. Hamster will not download or upgrade it.'
                  : kind === 'book'
                    ? 'The book is added without a request. Hamster will not download it.'
                    : 'The album is added without a request. Hamster will not download it or its other tracks.'}{' '}
                Nothing is saved until you confirm.
              </span>
            )}
            <small>Review the path before confirming. This preview expires in five minutes.</small>
          </div>
        )}
        {problem && <div role="alert">{problem}</div>}
        {done && <div role="status">{done}</div>}
        <div className="import-actions">
          {preview && (
            <button type="button" onClick={reset}>
              Cancel
            </button>
          )}
          <button className="primary" type="submit" disabled={!ready || !source.trim() || busy}>
            {preview ? linkInPlace ? <Link2 /> : <Copy /> : <ArrowRight />}
            {busy
              ? preview
                ? linkInPlace
                  ? 'Linking…'
                  : 'Copying…'
                : 'Checking…'
              : preview
                ? linkInPlace
                  ? newTitle
                    ? 'Add and link'
                    : 'Confirm link'
                  : 'Confirm copy'
                : 'Preview import'}
          </button>
        </div>
      </fieldset>
    </form>
  )
}
