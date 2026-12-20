import { useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, RefreshCw, Search, Trash2, X } from 'lucide-react'
import type { ItemDetail, Section } from './types'
import type { Api } from './api'
import './enrich.css'

type Props = {
  request: Api
  writable: boolean
  item: ItemDetail
  section: Section
  refresh: () => void
}
type Match = {
  providerId: string
  title: string
  year?: number
  creator?: string
  overview?: string
}
type Entry = {
  title: string
  position?: number
  discNumber?: number
  releaseDate?: string
  type?: string
  inLibrary?: boolean
}
const provider = {
  movies: 'TMDB',
  tvshows: 'TMDB',
  albums: 'MusicBrainz',
  artists: 'MusicBrainz',
  authors: 'Open Library',
  books: 'Open Library',
}

export default function Enrich(props: Props) {
  const [open, setOpen] = useState(false)
  if (!props.writable) return null
  return (
    <>
      <button aria-haspopup="dialog" onClick={() => setOpen(true)}>
        <RefreshCw />
        Metadata
      </button>
      {open &&
        createPortal(
          <Editor key={props.item.id} {...props} close={() => setOpen(false)} />,
          document.body
        )}
    </>
  )
}

function Editor({ request, item, section, refresh, close }: Props & { close: () => void }) {
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  const path = section + '/' + item.id
  const cache = useQueryClient()
  const link = useQuery({
    queryKey: ['metadata', path],
    queryFn: ({ signal }) =>
      request<{ providerId: string | null }>('discovery/' + path, undefined, signal),
  })
  const [term, setTerm] = useState(item.title.slice(0, 128))
  const [hits, setHits] = useState<Match[]>()
  const [selected, setSelected] = useState<Match>()
  const [entries, setEntries] = useState<Entry[]>()
  const [busy, setBusy] = useState(false)
  const [sync, setSync] = useState(false)
  const [notice, setNotice] = useState('')
  const [error, setError] = useState('')
  const linked = link.data?.providerId
  const id = linked || selected?.providerId
  const parts = section === 'albums' ? 'tracks' : section === 'tvshows' ? 'episodes' : undefined
  const related =
    section === 'albums'
      ? 'tracks'
      : section === 'artists'
        ? 'albums'
        : section === 'authors'
          ? 'works'
          : undefined
  async function run(task: () => Promise<void>) {
    if (busy) return
    setBusy(true)
    setError('')
    setNotice('')
    try {
      await task()
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  const creator = section === 'authors' || section === 'artists'
  const removable =
    !item.hasFile && !item.rows?.length && !(creator ? item.monitored : item.requested)
  async function remove() {
    if (
      !window.confirm(
        `Remove “${item.title}” from the shared library? This deletes the catalog entry for everyone and cannot be undone. Files are never removed.`
      )
    )
      return
    await request(path, { confirm: true }, undefined, 'DELETE')
    location.hash = '/' + section
    close()
    cache.removeQueries({ queryKey: ['metadata', path] })
    void cache.invalidateQueries({ queryKey: ['imports'] })
    refresh()
  }
  async function search() {
    setSelected(undefined)
    setHits(undefined)
    setEntries(undefined)
    setHits(
      await request<Match[]>(
        'discovery/search?kind=' + section + '&q=' + encodeURIComponent(term.trim())
      )
    )
  }
  async function update() {
    if (!id) return
    const result = await request<{ added: number }>(path + '/enrich', { providerId: id, sync })
    cache.setQueryData(['metadata', path], { providerId: id })
    await Promise.all(
      ['imports', 'episode-editor', 'recommendations'].map((key) =>
        cache.invalidateQueries({ queryKey: [key] })
      )
    )
    refresh()
    setNotice('Metadata updated.' + (sync ? ' Added ' + result.added + ' ' + parts + '.' : ''))
  }
  async function lookup() {
    if (!id || !related) return
    const key = id.replace(/^\/authors\//, '')
    setEntries(await request<Entry[]>(section + '/' + encodeURIComponent(key) + '/' + related))
  }
  return (
    <dialog ref={ref} className="metadata-editor" aria-label="Refresh metadata" onCancel={close}>
      <div className="metadata-head">
        <h2>{item.title}</h2>
        <button className="icon" aria-label="Close metadata" onClick={close}>
          <X />
        </button>
      </div>
      {link.isLoading && <p role="status">Loading link…</p>}
      {link.data && (
        <>
          {linked ? (
            <p>
              Linked to {provider[section]} · {linked}
            </p>
          ) : (
            <>
              <p>
                Choose the matching record on {provider[section]}. Your local title and files stay
                in place.
              </p>
              <form
                onSubmit={(e) => {
                  e.preventDefault()
                  void run(search)
                }}
              >
                <input
                  aria-label="Provider search"
                  disabled={busy}
                  maxLength={128}
                  value={term}
                  onChange={(e) => {
                    setTerm(e.target.value)
                    setSelected(undefined)
                    setHits(undefined)
                    setEntries(undefined)
                  }}
                />
                <button disabled={busy || !term.trim()}>
                  <Search />
                  Find match
                </button>
              </form>
              {hits?.length === 0 && <p>No matches found.</p>}
              {hits && (
                <div className="metadata-options">
                  {hits.map((match) => (
                    <button
                      key={match.providerId}
                      disabled={busy}
                      aria-pressed={selected?.providerId === match.providerId}
                      onClick={() => {
                        setSelected(match)
                        setEntries(undefined)
                        setError('')
                      }}
                    >
                      <span>
                        {[match.title, match.year, match.creator].filter(Boolean).join(' · ')}
                        <small>{match.overview || match.providerId}</small>
                      </span>
                      {selected?.providerId === match.providerId && <Check />}
                    </button>
                  ))}
                </div>
              )}
            </>
          )}
          {id && (
            <>
              {parts && (
                <label>
                  <input
                    type="checkbox"
                    checked={sync}
                    onChange={(e) => setSync(e.target.checked)}
                    disabled={busy}
                  />
                  Add missing {parts} without replacing existing entries
                </label>
              )}
              {!linked && section === 'tvshows' && (
                <p>Linking a show to TMDB disables manual episode creation.</p>
              )}
              <div className="metadata-buttons">
                {related && (
                  <button disabled={busy} onClick={() => run(lookup)}>
                    Browse {related}
                  </button>
                )}
                <button disabled={busy} className="primary" onClick={() => run(update)}>
                  {linked ? 'Refresh metadata' : 'Link and refresh'}
                </button>
              </div>
            </>
          )}
        </>
      )}
      {removable && (
        <div className="metadata-remove">
          <button disabled={busy} onClick={() => run(remove)}>
            <Trash2 /> Remove catalog entry
          </button>
          <small>Only empty entries without tags or activity can be removed.</small>
        </div>
      )}
      {busy && <p role="status">Working…</p>}
      {notice && <p role="status">{notice}</p>}
      {(error || link.error) && <p role="alert">{error || link.error?.message}</p>}
      {entries?.length === 0 && <p>No entries found.</p>}
      {entries && (
        <ul>
          {entries.map((entry, i) => (
            <li key={i}>
              <span>
                {entry.discNumber ? entry.discNumber + '.' + entry.position + ' · ' : ''}
                {entry.title}
              </span>
              <small>
                {[entry.type, entry.releaseDate, entry.inLibrary ? 'In library' : '']
                  .filter(Boolean)
                  .join(' · ')}
              </small>
            </li>
          ))}
        </ul>
      )}
    </dialog>
  )
}
