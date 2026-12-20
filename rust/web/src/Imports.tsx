import DownloadCleanup from './DownloadCleanup'
import { SyncAvailability } from './MediaFiles'
import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowRight, Copy, RefreshCw, Link2 } from 'lucide-react'
import type { Api } from './api'
import './imports.css'

type Preview = { token: string; title: string; destination: string; bytes: number }
type Props = { request: Api; writable: boolean }

type Source = { relativePath: string; kind: string }
type Pending = { id: string; title: string; outputPath: string }
type Inventory = { entries: Source[]; importing: Pending[]; truncated: boolean; skipped: number }
export default function Imports({ request, writable }: Props) {
  const [page, setPage] = useState('Scan a folder')
  const [source, setSource] = useState<Source>()
  return (
    <>
      <div className="import-tabs">
        {['Scan a folder', 'Downloads', ...(writable ? ['Choose a file'] : [])].map((label) => (
          <button
            key={label}
            aria-pressed={page === label}
            onClick={() => {
              setSource(undefined)
              setPage(label)
            }}
          >
            {label}
          </button>
        ))}
      </div>
      {page === 'Scan a folder' ? (
        <FolderScan request={request} writable={writable} />
      ) : page === 'Downloads' ? (
        <Downloads
          request={request}
          writable={writable}
          choose={(item) => {
            setSource(item)
            setPage('Choose a file')
          }}
        />
      ) : (
        <ImportForm request={request} initial={source} />
      )}
      {writable && page === 'Scan a folder' && <SyncAvailability request={request} />}
    </>
  )
}

function Downloads({ request, writable, choose }: Props & { choose: (item: Source) => void }) {
  const cache = useQueryClient()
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
  return (
    <section className="import-file">
      <h2>Downloads</h2>
      <p>Check completed transfers and files in the downloads folder. Imports keep originals in place.</p>
      <fieldset disabled={busy || files.isFetching}>
        <div className="import-heading">
          <button onClick={() => void files.refetch()} type="button" aria-label="Refresh files">
            <RefreshCw />
          </button>
          {writable && (
            <button style={{ width: 'auto' }} type="button" onClick={() => void run()}>
              Check clients
            </button>
          )}
        </div>
        {(busy || files.isFetching) && <small>Checking downloads…</small>}
        {(error || files.error) && <p role="alert">{error || files.error?.message}</p>}
        {message && <p role="status">{message}</p>}
        {files.data && (
          <>
            <strong>Awaiting import · {files.data.importing.length}</strong>
            {files.data.importing.map((row) => (
              <div key={row.id} className="import-match">
                <div>
                  <span>{row.title}</span>
                  {writable && selected !== row.id && (
                    <button onClick={() => setSelected(row.id)}>Review</button>
                  )}
                </div>
                <code>{row.outputPath}</code>
                {selected === row.id && writable && (
                  <div className="import-plan">
                    <small>
                      Copy this file only if it matches its linked library entry exactly. Folders
                      and uncertain matches require manual selection.
                    </small>
                    <div className="import-actions">
                      <button onClick={() => setSelected('')}>Cancel</button>
                      <button className="primary" onClick={() => void run(row.id)}>
                        Confirm import
                      </button>
                    </div>
                  </div>
                )}
              </div>
            ))}
            <strong>Other media files · {files.data.entries.length}</strong>
            <small>Check that each transfer has finished before choosing a file.</small>
            {(files.data.truncated || files.data.skipped > 0) && (
              <small>Partial folder results. {files.data.skipped} entries could not be read.</small>
            )}
            {files.data.entries.map((item) => (
              <div key={item.relativePath} className="import-match">
                <div>
                  <code>{item.relativePath}</code>
                  {writable && (
                    <button onClick={() => choose(item)}>
                      Choose <ArrowRight />
                    </button>
                  )}
                </div>
              </div>
            ))}
          </>
        )}
      </fieldset>
      {writable && <DownloadCleanup request={request} refresh={() => void files.refetch()} />}
    </section>
  )
}

type Folder = { id: string; name: string; media: string | null }
type Candidate = { path: string; matches: { id: string; label: string }[] }
type Report = { files: Candidate[]; registered: number; skipped: number; truncated: boolean }
const types = [
  ['movie', 'movies', 'Movies'],
  ['episode', 'tv', 'TV episodes'],
  ['track', 'music', 'Tracks'],
  ['book', 'books', 'Books'],
]

function FolderScan({ request, writable }: Props) {
  const cache = useQueryClient()
  const roots = useQuery({
    queryKey: ['imports', 'roots'],
    queryFn: ({ signal }) => request<Folder[]>('imports/roots', undefined, signal),
  })
  const [selected, setSelected] = useState('')
  const [kind, setKind] = useState('movie')
  const [report, setReport] = useState<Report>()
  const [error, setError] = useState('')
  const [success, setSuccess] = useState('')
  const [busy, setBusy] = useState(false)
  const [review, setReview] = useState<Preview & { path: string }>()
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
    reset()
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
  function reset() {
    setReport(undefined)
    setError('')
    setSuccess('')
    setReview(undefined)
  }
  async function run(work: () => Promise<void>) {
    setError('')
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
  function scan() {
    reset()
    void run(async () =>
      setReport(await request<Report>('imports/candidates?rootId=' + selected + '&kind=' + kind))
    )
  }
  function choose(path: string, targetId: string) {
    void run(async () => {
      const plan = await request<Preview>('imports/preview', {
        source: path,
        kind,
        targetId,
        rootId: selected,
        linkInPlace: true,
      })
      setReview({ ...plan, path })
    })
  }
  function confirm() {
    if (!review || !report) return
    void run(async () => {
      await request('imports/confirm', { token: review.token })
      setReport({
        ...report,
        files: report.files.filter((file) => file.path !== review.path),
        registered: report.registered + 1,
      })
      setSuccess('Linked ' + review.title + '. Scan again to refresh suggestions.')
      setReview(undefined)
      void cache.invalidateQueries({ queryKey: ['library'] })
      void cache.invalidateQueries({ queryKey: ['imports', 'targets'] })
    })
  }
  return (
    <section className="import-file">
      <h2>Find existing files</h2>
      <p>
        Compare a library folder with your catalog. Scanning leaves files and records unchanged.
      </p>
      <fieldset disabled={busy}>
        <div className="import-scan">
          <select
            aria-label="Registered folder"
            value={selected}
            onChange={(e) => {
              reset()
              setSelected(e.target.value)
              const media = roots.data?.find((row) => row.id === e.target.value)?.media
              setKind(types.find((row) => row[1] === media)?.[0] ?? 'movie')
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
          <select
            aria-label="Scan for"
            disabled={!!folder?.media}
            value={kind}
            onChange={(e) => {
              reset()
              setKind(e.target.value)
            }}
          >
            {types.map(([key, , label]) => (
              <option value={key} key={key}>
                {label}
              </option>
            ))}
          </select>
          <button className="primary" disabled={!folder} onClick={scan}>
            {busy ? 'Working…' : 'Scan folder'}
          </button>
        </div>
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
        {(error || roots.error) && <p role="alert">{error || roots.error?.message}</p>}
        {success && <p role="status">{success}</p>}
        {report && (
          <>
            <p role="status">
              {report.files.length} unregistered · {report.registered} registered · {report.skipped}{' '}
              skipped
            </p>
            {report.truncated && (
              <small>Partial results. The scan reached its time, depth or result limit.</small>
            )}
            {report.files.map((file) => (
              <div key={file.path} className="import-match">
                <code>{file.path}</code>
                {review?.path === file.path ? (
                  <div className="import-plan">
                    <strong>{review.title}</strong>
                    <code>{review.destination}</code>
                    <small>
                      {review.bytes.toLocaleString()} bytes · Only the catalog will change.
                    </small>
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
                        <button disabled={!!review} onClick={() => choose(file.path, item.id)}>
                          Review <ArrowRight />
                        </button>
                      )}
                    </div>
                  ))
                ) : (
                  <small>
                    {writable
                      ? 'No suggestion. Use “Choose a file” to match this path manually.'
                      : 'No suggestion.'}
                  </small>
                )}
              </div>
            ))}
          </>
        )}
      </fieldset>
    </section>
  )
}

function ImportForm({ request, initial }: { request: Api; initial?: Source }) {
  const cache = useQueryClient()
  const [linkInPlace, setLink] = useState(false)
  const [kind, setKind] = useState(initial?.kind ?? 'movie')
  const [source, setSource] = useState(initial?.relativePath ?? '')
  const [query, setQuery] = useState('')
  const [target, setTarget] = useState('')
  const [preview, setPreview] = useState<Preview>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [done, setDone] = useState('')
  const sources = useQuery({
    queryKey: ['imports', 'sources'],
    enabled: !linkInPlace,
    queryFn: ({ signal }) =>
      request<{ title: string; path: string }[]>('imports/sources', undefined, signal),
  })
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
    setError('')
    setDone('')
  }
  async function submit() {
    setError('')
    setDone('')
    setBusy(true)
    try {
      if (preview) {
        await request('imports/confirm', { token: preview.token })
        setDone(
          linkInPlace
            ? 'Linked ' + preview.title + ' in place.'
            : 'Copied ' + preview.title + ' to your library.'
        )
        setPreview(undefined)
        setTarget('')
        setSource('')
        void cache.invalidateQueries()
      } else {
        setPreview(
          await request<Preview>('imports/preview', { source, kind, targetId: target, linkInPlace })
        )
      }
    } catch (e) {
      setError((e as Error).message)
      setPreview(undefined)
    } finally {
      setBusy(false)
    }
  }
  const problem = error || (!linkInPlace && sources.error?.message) || targets.error?.message
  return (
    <form
      className="import-file"
      onSubmit={(e) => {
        e.preventDefault()
        void submit()
      }}
    >
      <h2>Import a file</h2>
      <p>
        {linkInPlace
          ? 'Register an existing file in its current folder. Only the database changes.'
          : 'Copy a finished download to an existing library entry. The original stays in place.'}
      </p>
      <fieldset disabled={busy}>
        <div className="import-heading">
          <div className="import-mode">
            {[false, true].map((link) => (
              <button
                type="button"
                key={String(link)}
                aria-pressed={link === linkInPlace}
                onClick={() => {
                  reset()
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
        {!linkInPlace && !!sources.data?.length && (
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
        <strong>Library entry</strong>
        <div className="import-filters">
          <select
            aria-label="Media type"
            value={kind}
            onChange={(e) => {
              reset()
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
        </div>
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
        {preview && (
          <div className="import-plan">
            <strong>{preview.title}</strong>
            <span>{preview.bytes.toLocaleString()} bytes</span>
            <code>{preview.destination}</code>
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
          <button className="primary" type="submit" disabled={!target || !source.trim() || busy}>
            {preview ? linkInPlace ? <Link2 /> : <Copy /> : <ArrowRight />}
            {busy
              ? preview
                ? linkInPlace
                  ? 'Linking…'
                  : 'Copying…'
                : 'Checking…'
              : preview
                ? linkInPlace
                  ? 'Confirm link'
                  : 'Confirm copy'
                : 'Preview import'}
          </button>
        </div>
      </fieldset>
    </form>
  )
}
