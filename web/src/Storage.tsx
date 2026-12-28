import { useEffect, useRef, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ArrowUpRight, HardDrive, RefreshCw, Image as ImageIcon } from 'lucide-react'
import type { Context } from './Tools'
import type { Api } from './api'
import { CatalogCover } from './CatalogCover'
import { fileSize } from './FileRow'
import './storage.css'
import { artworkUrl, isRemoteArtwork } from './artwork'

const names = { movies: 'Movies', tvshows: 'TV episodes', albums: 'Music', books: 'Books' }
type Kind = keyof typeof names
type Entry = { section: Kind; id: string; title: string; art?: string | null }
type FileInfo = Entry & {
  bytes: number
  quality?: string
  codec?: string
  variant?: boolean
  copies?: number
  suggestion?: 'upgrade' | 'transcode'
}
type Report = {
  folders: {
    id: string
    name: string
    bytes: number
    growth: number
    volume?: { free: number; total: number; device: string }
  }[]
  sections: { section: Kind; files: number; bytes: number }[]
  qualities: { quality: string; bytes: number; files: number }[]
  largest: FileInfo[]
  copies: FileInfo[]
  video: FileInfo[]
  artwork: Entry[]
  extra: number
  links: number
  missing: number
}
function size(n: number) {
  return n >= 2 ** 40 ? (n / 2 ** 40).toFixed(2) + ' TiB' : fileSize(n)
}
const views = {
  largest: 'Largest files',
  copies: 'Extra copies',
  video: 'Video review',
  qualities: 'Quality',
  artwork: 'Artwork',
}
const href = (row: Entry) => '#/' + row.section + '/' + row.id


type Check = Entry & { issue: string }
type Page = { items: Entry[]; more: boolean }
function batchPath(cursor?: Entry, missing = false) {
  const params = new URLSearchParams({ missing: String(missing) })
  if (cursor) {
    params.set('after', cursor.id)
    params.set('section', cursor.section)
  }
  return 'storage/artwork?' + params
}

// Checks a cover through the server's artwork cache, so the browser never asks the upstream
// directly. The cache answers an unreachable or broken upstream with a placeholder.
async function inspectCover(item: Entry, signal: AbortSignal): Promise<string> {
  const url = isRemoteArtwork(item.art) ? artworkUrl(item.art, 'poster') : undefined
  if (!url) return 'Skipped · unsupported URL'
  const timer = new AbortController()
  const timeout = setTimeout(() => timer.abort(), 8000)
  const cancel = () => timer.abort()
  signal.addEventListener('abort', cancel, { once: true })
  let blob: Blob
  try {
    const res = await fetch(url, { signal: timer.signal, credentials: 'same-origin' })
    if (!res.ok || res.headers.get('X-Artwork') === 'placeholder') return 'Could not load'
    blob = await res.blob()
  } catch {
    return signal.aborted ? '' : timer.signal.aborted ? 'Timed out' : 'Could not load'
  } finally {
    clearTimeout(timeout)
    signal.removeEventListener('abort', cancel)
  }
  const local = URL.createObjectURL(blob)
  try {
    return await new Promise((resolve) => {
      const image = new Image()
      image.onload = () =>
        resolve(
          Math.min(image.naturalWidth, image.naturalHeight) < 100
            ? 'Tiny · ' + image.naturalWidth + ' × ' + image.naturalHeight
            : ''
        )
      image.onerror = () => resolve('Could not load')
      image.src = local
    })
  } finally {
    URL.revokeObjectURL(local)
  }
}

function CoverIssue({ row, issue }: { row: Entry; issue: string }) {
  return (
    <a className="storage-file" href={href(row)}>
      <CatalogCover section={row.section} />
      <div>
        <strong>{row.title}</strong>
        <small>
          {row.section === 'tvshows' ? 'TV shows' : names[row.section]} · {issue}
        </small>
      </div>
      <ArrowUpRight />
    </a>
  )
}

function Artwork({ request, report }: { request: Api; report: Report }) {
  const [issues, setIssues] = useState<Check[]>([])
  const [cursor, setCursor] = useState<Entry>()
  const [end, setEnd] = useState(false)
  const [count, setCount] = useState(0)
  const [running, setRunning] = useState(false)
  const [error, setError] = useState('')
  const [missing, setMissing] = useState(report.artwork)
  const [more, setMore] = useState(report.missing > report.artwork.length)
  const [fetching, setFetching] = useState(false)
  const [missingError, setMissingError] = useState(false)
  const job = useRef<AbortController | null>(null)
  const missingJob = useRef<AbortController | null>(null)
  useEffect(
    () => () => {
      job.current?.abort()
      missingJob.current?.abort()
    },
    []
  )
  async function moreMissing() {
    if (fetching) return
    setFetching(true)
    setMissingError(false)
    const controller = (missingJob.current = new AbortController())
    try {
      const next = await request<Page>(
        batchPath(missing.at(-1), true),
        undefined,
        controller.signal
      )
      setMissing([...missing, ...next.items])
      setMore(next.more)
    } catch {
      if (!controller.signal.aborted) setMissingError(true)
    } finally {
      setFetching(false)
    }
  }
  async function start() {
    if (job.current) return
    const controller = (job.current = new AbortController())
    const signal = controller.signal
    setRunning(true)
    setError('')
    try {
      const page = await request<Page>(batchPath(end ? undefined : cursor), undefined, signal)
      if (signal.aborted) return
      if (end) {
        setIssues([])
        setCount(0)
        setCursor(undefined)
        setEnd(false)
      }
      let next = 0
      // Advance only through contiguous completed entries. Cancelling leaves
      // the cursor ready to resume at the first unfinished title.
      const finished = new Map<number, string>()
      let done = 0
      async function worker() {
        while (!signal.aborted && next < page.items.length) {
          const i = next++
          const reason = await inspectCover(page.items[i], signal)
          if (signal.aborted) return
          finished.set(i, reason)
          while (finished.has(done)) {
            const item = page.items[done],
              issue = finished.get(done)
            if (issue) setIssues((list) => [...list, { ...item, issue }])
            setCount((n) => n + 1)
            setCursor(item)
            done++
          }
        }
      }
      await Promise.all([worker(), worker(), worker()])
      if (!signal.aborted) setEnd(!page.more)
    } catch {
      if (!signal.aborted) setError('Could not get the next covers. Try again.')
    } finally {
      job.current = null
      setRunning(false)
    }
  }
  return (
    <>
      <div className="storage-line">
        <h3>Cover links</h3>
        {report.links > 0 && (
          <button onClick={() => (running ? job.current?.abort() : void start())}>
            <ImageIcon />
            {running
              ? 'Stop check'
              : end
                ? 'Check again'
                : count
                  ? 'Check next batch'
                  : 'Check covers'}
          </button>
        )}
      </div>
      {report.links > 0 ? (
        <p>
          Check up to 32 covers at a time. Your browser contacts TMDB, Open Library and Cover Art
          Archive over HTTPS without a referrer. Other hosts are skipped. Covers under 100 pixels on
          either side are flagged.
        </p>
      ) : (
        <p>No catalog cover links to check.</p>
      )}
      {(running || count > 0 || end) && (
        <div className="storage-status">
          <progress
            aria-label="Cover checks"
            max={Math.max(report.links, count, 1)}
            value={count}
          />
          <small role="status">
            {running ? 'Checking' : end ? 'Finished' : 'Paused'} · {count} of {report.links}{' '}
            reviewed · {issues.length} to inspect
          </small>
        </div>
      )}
      {error && <p role="alert">{error}</p>}
      {issues.map((row) => (
        <CoverIssue key={href(row)} row={row} issue={row.issue} />
      ))}
      <h3 className="storage-missing">Missing links · {report.missing.toLocaleString()}</h3>
      {report.missing > 0 ? (
        <p>
          Open a title to review its metadata. Albums may still have artwork embedded in their audio
          files.
        </p>
      ) : (
        <p>Every catalog title has a cover link.</p>
      )}
      {missing.map((row) => (
        <CoverIssue key={href(row)} row={row} issue="No cover link" />
      ))}
      {missingError && <p role="alert">Could not load more titles. Try again.</p>}
      {more && (
        <button disabled={fetching} onClick={() => void moreMissing()}>
          {fetching ? 'Loading…' : 'Show more missing links'}
        </button>
      )}
    </>
  )
}

function Capacity({ folders }: { folders: Report['folders'] }) {
  const disks = new Map<string, { growth: number; count: number }>()
  for (const f of folders)
    if (f.volume) {
      const key = f.volume.device,
        disk = disks.get(key) ?? { growth: 0, count: 0 }
      disks.set(key, { growth: disk.growth + f.growth, count: disk.count + 1 })
    }
  return (
    <>
      <div className="storage-line">
        <h3>Library folders</h3>
        <a href="#/tools/imports">
          Find unregistered files <ArrowUpRight />
        </a>
      </div>
      {!folders.length ? (
        <p>
          <a href="#/tools/media">Add a library folder</a> to see capacity.
        </p>
      ) : (
        <>
          {folders.map(({ name, id, bytes, growth, volume: v }) => {
            const disk = v && disks.get(v.device)
            const days = v && disk && disk.growth > 0 ? (v.free / disk.growth) * 30 : null
            const estimate =
              days === null || days >= 730
                ? ''
                : days < 1
                  ? 'Under a day left'
                  : 'About ' +
                    Math.round(days) +
                    (Math.round(days) === 1 ? ' day' : ' days') +
                    ' left'
            const low = v && v.total > 0 && (v.free / v.total < 0.1 || (days !== null && days < 30))
            return (
              <div key={id} className="storage-volume" data-low={low}>
                <HardDrive />
                <div>
                  <strong>{name}</strong>
                  <small>
                    {size(bytes)} indexed · +{size(growth)} in 30 days
                  </small>
                </div>
                <div>
                  {v && v.total > 0 ? (
                    <>
                      <progress
                        aria-label={name + ' space used'}
                        max={v.total}
                        value={v.total - v.free}
                      />
                      <small>
                        {[
                          size(v.free) + ' free of ' + size(v.total),
                          disk && disk.count > 1 ? 'Shared by ' + disk.count + ' folders' : '',
                          estimate,
                        ]
                          .filter(Boolean)
                          .join(' · ')}
                      </small>
                    </>
                  ) : (
                    <small>Capacity unavailable</small>
                  )}
                </div>
              </div>
            )
          })}
          <p>
            Free space covers the whole volume. Estimates use 30 days of additions across its
            library folders. Rescans, shared blocks and other disk usage can skew them.
          </p>
        </>
      )}
    </>
  )
}

export default function Storage({ context }: { context: Context }) {
  const [view, setView] = useState<keyof typeof views>('largest')
  const { data, error, refetch, isFetching, dataUpdatedAt } = useQuery({
    queryKey: ['storage', context.user.id],
    queryFn: ({ signal }) => context.request<Report>('storage', undefined, signal),
    refetchOnWindowFocus: false,
  })
  const total = data?.sections.reduce((s, x) => s + x.bytes, 0) ?? 0
  return (
    <section className="storage-view">
      <div className="storage-line">
        <h2>{data ? size(total) + ' indexed' : 'Library storage'}</h2>
        <button disabled={isFetching} onClick={() => void refetch()}>
          <RefreshCw />
          Refresh
        </button>
      </div>
      {error && <p role="alert">Storage report unavailable. Try refreshing.</p>}
      {!data && isFetching && <p role="status">Reading library and volume sizes…</p>}
      {data && (
        <>
          <div className="storage-bar">
            {data.sections.map((s) => (
              <i
                key={s.section}
                data-kind={s.section}
                style={{ width: (s.bytes / (total || 1)) * 100 + '%' }}
              />
            ))}
          </div>
          <div className="storage-split">
            {data.sections.map((s) => (
              <a key={s.section} href={'#/' + s.section}>
                <i data-kind={s.section} />
                {names[s.section]} <strong>{size(s.bytes)}</strong>
                <small>{s.files.toLocaleString()} files</small>
              </a>
            ))}
          </div>
          <p>
            Indexed sizes count every file and video version at its full logical size. Hard links
            can share the same disk space.
          </p>
          <Capacity folders={data.folders} />
          <nav className="section-tabs" aria-label="Storage report">
            {(Object.keys(views) as (keyof typeof views)[]).map((k) => (
              <button key={k} aria-pressed={view === k} onClick={() => setView(k)}>
                {views[k]}
              </button>
            ))}
          </nav>
          {view === 'copies' && (
            <p>
              {size(data.extra)} in smaller copies of the same item. Versions may be intentional or
              share disk blocks. Review each title before removing files.
            </p>
          )}
          {view === 'largest' && (
            <p>
              Largest indexed files, including ready video versions.{' '}
              <a href="#/tools/versions">Manage video versions</a>
            </p>
          )}
          {view === 'video' && (
            <p>
              Review SD sources for upgrades and older codecs at 10 GiB or more for transcoding.
              Titles with a ready version are excluded. Creating another version takes additional
              space. <a href="#/tools/versions">Manage video versions</a>
            </p>
          )}
          {view === 'artwork' ? (
            <Artwork key={dataUpdatedAt} request={context.request} report={data} />
          ) : (
            <>
              {view === 'qualities'
                ? data.qualities.map((q) => (
                    <div key={q.quality} className="storage-quality">
                      <strong>{q.quality}</strong>
                      <progress aria-label={q.quality} max={total || 1} value={q.bytes} />
                      <span>
                        {size(q.bytes)} · {q.files} files
                      </span>
                    </div>
                  ))
                : data[view].map((x, i) => {
                    const hint =
                      x.suggestion === 'transcode'
                        ? 'Review for transcoding'
                        : x.suggestion === 'upgrade'
                          ? 'Check for an HD release'
                          : ''
                    return (
                      <a className="storage-file" href={href(x)} key={x.id + i}>
                        <CatalogCover section={x.section} src={x.art} />
                        <div>
                          <strong>{x.title}</strong>
                          <small>
                            {[
                              names[x.section],
                              x.copies ? x.copies + ' files' : x.quality,
                              x.codec,
                              x.variant ? 'Video version' : '',
                            ]
                              .filter(Boolean)
                              .join(' · ')}
                          </small>
                          {hint && <small className="storage-hint">{hint}</small>}
                        </div>
                        <span>{size(x.bytes)}</span>
                        <ArrowUpRight />
                      </a>
                    )
                  })}
              {!data[view].length && <p>No entries in this report.</p>}
              {data[view].length === (view === 'qualities' ? 15 : 40) && (
                <p>Showing the first {data[view].length} entries.</p>
              )}
            </>
          )}
        </>
      )}
    </section>
  )
}
