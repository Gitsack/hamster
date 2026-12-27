import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  ArrowLeft,
  CheckCircle2,
  CircleAlert,
  Disc3,
  FolderSearch,
  Headphones,
  Layers,
  Tv,
} from 'lucide-react'
import type { Api } from './api'
import { fileSize } from './ImportRows'
import { CatalogCover } from './CatalogCover'
import './pack-import.css'

type Kind = 'track' | 'episode' | 'audiobook' | 'book'
const packs = {
  episode: {
    icon: Tv,
    label: 'Season pack',
    find: 'a show',
    hint: 'Series title',
    folder: 'Show/Season 01',
    files: 'video',
    section: 'tvshows',
  },
  track: {
    icon: Disc3,
    label: 'Album',
    find: 'an album',
    hint: 'Artist or album',
    folder: 'Artist/Album',
    files: 'audio',
    section: 'albums',
  },
  audiobook: {
    icon: Headphones,
    label: 'Audiobook',
    find: 'an audiobook',
    hint: 'Author or title',
    folder: 'Author/Title',
    files: 'audio',
    section: 'books',
  },
  book: {
    icon: Layers,
    label: 'Comics & magazines',
    find: 'a series',
    hint: 'Series title',
    folder: 'Series 001-012',
    files: 'book',
    section: 'books',
  },
} as const
type Method = 'copy' | 'move' | 'hardlink'
export type FolderSelection = { folder?: string; kind?: Kind; collection?: string }
type Collection = { id: string; label: string; art?: string }
type File = {
  source: string
  id?: string
  target?: string
  destination?: string
  strong?: boolean
  duplicate?: boolean
  bytes?: number
  problem?: string
}
type Review = { token?: string; partial: boolean; files: File[] }
type Result = { count: number; stopped?: number; reason?: string; pending?: boolean }
type Props = { initial: FolderSelection; request: Api; close: () => void; folders: string[] }
const methods = {
  copy: 'Make an independent library copy. Keep the download unchanged.',
  hardlink:
    'Share one file between both locations. Changes affect both names. Requires the same filesystem.',
  move: 'Remove the original name after each library file is registered. Requires a writable download folder on the same filesystem. Never move files in use or seeding.',
}

export default function PackImport({ initial, request, close, folders }: Props) {
  const cache = useQueryClient()
  const [kind, setKind] = useState<Kind>(initial.kind ?? 'episode')
  const [folder, setFolder] = useState(initial.folder ?? '')
  const [method, setMethod] = useState<Method>('copy')
  const [search, setSearch] = useState('')
  const [id, setId] = useState(initial.collection ?? '')
  const [locked, setLocked] = useState(!!initial.collection)
  const [review, setReview] = useState<Review>()
  const [result, setResult] = useState<Result>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [selected, setSelected] = useState<number[]>([])
  const [accepted, setAccepted] = useState(false)
  const pack = packs[kind]
  const params = new URLSearchParams({ kind, q: search.trim() })
  if (locked) params.set('id', id)
  const catalog = useQuery({
    queryKey: ['imports', 'collections', params.toString()],
    queryFn: ({ signal }) =>
      request<Collection[]>('imports/collections?' + params, undefined, signal),
    refetchOnWindowFocus: false,
  })
  const chosen = catalog.data?.find((row) => row.id === id)
  function reset() {
    setReview(undefined)
    setError('')
    setResult(undefined)
    setAccepted(false)
    setSelected([])
  }
  function clearCollection() {
    setId('')
    setSearch('')
    setLocked(false)
  }
  const strong = (files: File[]) =>
    files.flatMap((f, i) => (f.strong && !f.problem && !f.duplicate ? [i] : []))
  async function preview() {
    if (!chosen || busy || !folder.trim()) return
    reset()
    setBusy(true)
    try {
      const plan = await request<Review>('imports/pack/preview', {
        folder: folder.replace(/\/+$/, ''),
        method,
        kind,
        collection: id,
      })
      setReview(plan)
      setSelected(strong(plan.files))
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  async function publish() {
    if (!review?.token || busy || !selected.length || (method === 'move' && !accepted)) return
    if (
      method === 'move' &&
      !window.confirm(
        'Move ' +
          selected.length +
          ' files into the library and remove their original names from the download folder?'
      )
    )
      return
    setBusy(true)
    setError('')
    try {
      const completed = await request<Result>('imports/pack/confirm', {
        token: review.token,
        selected: [...selected].sort((a, b) => a - b),
        move_sources: method === 'move',
      })
      setResult(completed)
    } catch (e) {
      setError((e as Error).message + ' Check the library before previewing again.')
      setReview(undefined)
    } finally {
      for (const key of [
        'library',
        'imports',
        'activity',
        'activityCounts',
        'dashboard-queue',
        'dashboard',
        'missing',
      ])
        void cache.invalidateQueries({ queryKey: [key] })
      setBusy(false)
    }
  }
  const files = review?.files ?? []
  const ready = strong(files)
  const size = selected.reduce((sum, i) => sum + (files[i]?.bytes ?? 0), 0)
  function toggle(index: number) {
    const entry = files[index]
    setSelected((current) =>
      current.includes(index)
        ? current.filter((i) => i !== index)
        : [
            ...current.filter(
              (i) =>
                // Every part of an audiobook belongs to the same title.
                (kind === 'audiobook' || files[i].id !== entry.id) &&
                files[i].destination?.toLowerCase() !== entry.destination?.toLowerCase()
            ),
            index,
          ]
    )
    setAccepted(false)
  }
  return (
    <section className="import-file pack-import">
      <div className="import-heading">
        <h2>Match a download folder</h2>
        <button disabled={busy} onClick={close}>
          <ArrowLeft />
          Downloads
        </button>
      </div>
      {!review ? (
        <fieldset disabled={busy}>
          <div className="import-mode" role="group" aria-label="Folder contents">
            {(Object.keys(packs) as Kind[]).map((option) => {
              const { icon: Icon, label } = packs[option]
              return (
                <button
                  key={option}
                  aria-pressed={kind === option}
                  onClick={() => {
                    if (kind !== option) {
                      setKind(option)
                      clearCollection()
                      reset()
                    }
                  }}
                >
                  <Icon />
                  {label}
                </button>
              )
            })}
          </div>
          <label>
            Folder inside the download root
            <input
              value={folder}
              autoComplete="off"
              list="pack-folders"
              onChange={(e) => setFolder(e.target.value)}
              placeholder={pack.folder}
            />
            <datalist id="pack-folders">
              {folders.map((f) => (
                <option key={f} value={f} />
              ))}
            </datalist>
          </label>
          <div className="pack-fields">
            <label>
              Find {pack.find}
              <input
                type="search"
                value={search}
                onChange={(e) => {
                  clearCollection()
                  setSearch(e.target.value)
                }}
                placeholder={pack.hint}
              />
            </label>
            <label>
              Match against
              <select
                value={chosen?.id ?? ''}
                onChange={(e) => setId(e.target.value)}
                disabled={locked || !catalog.data?.length}
              >
                <option value="">
                  {catalog.isPending
                    ? 'Looking up…'
                    : catalog.data?.length
                      ? 'Choose from library…'
                      : 'No matching entries'}
                </option>
                {catalog.data?.map((row) => (
                  <option key={row.id} value={row.id}>
                    {row.label}
                  </option>
                ))}
              </select>
            </label>
          </div>
          {catalog.error && <p role="alert">{catalog.error.message}</p>}
          <label>
            Import method
            <select value={method} onChange={(e) => setMethod(e.target.value as Method)}>
              <option value="copy">Copy</option>
              <option value="hardlink">Hardlink</option>
              <option value="move">Move</option>
            </select>
          </label>
          <p>{methods[method]}</p>
          <div className="import-toolbar">
            <small>Only finished files at least one minute old are eligible.</small>
            <button
              className="primary"
              disabled={!chosen || !folder.trim()}
              onClick={() => void preview()}
            >
              <FolderSearch />
              {busy ? 'Checking…' : 'Preview matches'}
            </button>
          </div>
        </fieldset>
      ) : (
        <>
          <div className="pack-head">
            <CatalogCover src={chosen?.art} section={pack.section} />
            <div>
              <strong>{chosen?.label}</strong>
              <code>{folder}</code>
              <small>
                {ready.length} strong ·{' '}
                {files.filter((f) => !f.problem && (!f.strong || f.duplicate)).length} to review ·{' '}
                {files.filter((f) => f.problem).length} skipped
              </small>
            </div>
            <button disabled={busy} onClick={reset}>
              {result ? 'Match another' : 'Edit'}
            </button>
          </div>
          {result ? (
            <div className="import-plan">
              <p role="status">
                {result.count} of {selected.length} files imported.
              </p>
              {result.stopped != null && (
                <p role="alert">
                  Stopped at {files[result.stopped]?.source}. {result.reason}
                </p>
              )}
              {result.pending && (
                <p>Some files still need review. The download stays in Activity.</p>
              )}
            </div>
          ) : (
            <>
              {!files.length ? (
                <p>No supported {pack.files} files in this folder.</p>
              ) : (
                <>
                  {review.partial && (
                    <p role="alert">
                      Partial scan. Review a smaller folder to include missing files. Up to{' '}
                      {kind === 'audiobook' ? 500 : 100} files are shown.
                    </p>
                  )}
                  <div className="import-toolbar">
                    <p>Verify matches before importing. Duplicate choices replace each other.</p>
                    <button
                      disabled={busy || (!selected.length && !ready.length)}
                      onClick={() => {
                        setSelected(selected.length ? [] : ready)
                        setAccepted(false)
                      }}
                    >
                      {selected.length ? 'Clear selection' : 'Select strong matches'}
                    </button>
                  </div>
                  <div className="pack-rows">
                    {files.map((f, i) => (
                      <label
                        key={f.source}
                        className="pack-file"
                        data-checked={selected.includes(i)}
                      >
                        <input
                          type="checkbox"
                          checked={selected.includes(i)}
                          disabled={!!f.problem || busy}
                          onChange={() => toggle(i)}
                          aria-label={'Import ' + f.source}
                        />
                        <span>
                          <strong>{f.target ?? f.source}</strong>
                          {f.target && <code>{f.source}</code>}
                          {f.destination && <code>→ {f.destination}</code>}
                        </span>
                        <span className="pack-state">
                          {f.problem ? (
                            <small>{f.problem}</small>
                          ) : f.duplicate || !f.strong ? (
                            <small className="pack-review">
                              <CircleAlert />
                              {f.duplicate ? 'Duplicate' : 'Review'}
                            </small>
                          ) : (
                            <small className="pack-good">
                              <CheckCircle2 />
                              Strong match
                            </small>
                          )}
                          <code>{fileSize(f.bytes)}</code>
                        </span>
                      </label>
                    ))}
                  </div>
                  {review.token && (
                    <div className="pack-confirm">
                      {method === 'move' ? (
                        <label>
                          <input
                            type="checkbox"
                            checked={accepted}
                            disabled={busy}
                            onChange={(e) => setAccepted(e.target.checked)}
                          />
                          Remove the selected download names after import. These files are no longer
                          in use.
                        </label>
                      ) : (
                        <p>{methods[method]}</p>
                      )}
                      <div className="import-toolbar">
                        <small>
                          {selected.length} selected · {fileSize(size)} · Stops at the first error
                        </small>
                        <button
                          className="primary"
                          disabled={busy || !selected.length || (method === 'move' && !accepted)}
                          onClick={() => void publish()}
                        >
                          {busy
                            ? 'Importing…'
                            : { copy: 'Copy', hardlink: 'Hardlink', move: 'Move' }[method] +
                              ' ' +
                              selected.length +
                              (selected.length === 1 ? ' file' : ' files')}
                        </button>
                      </div>
                    </div>
                  )}
                </>
              )}
            </>
          )}
        </>
      )}
      {error && <p role="alert">{error}</p>}
    </section>
  )
}
