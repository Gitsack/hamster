import { useLayoutEffect, useRef, useState, type FormEvent } from 'react'
import { createPortal } from 'react-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { ListVideo, Plus, Trash2, X } from 'lucide-react'
import type { Api } from './api'
import type { ItemDetail } from './types'
import './tv-actions.css'

type Props = { request: Api; writable: boolean; item: ItemDetail }
type Episode = {
  id: string
  episodeNumber: number
  title: string | null
  requested: boolean
  hasFile: boolean
  episodeFileId: string | null
  downloading: boolean
}
type Season = { seasonNumber: number; title: string | null; episodes: Episode[] }
type Show = { tmdbId: string | null; seasons: Season[] }

export default function TvActions(props: Props) {
  const [open, setOpen] = useState(false)
  if (!props.writable) return null
  return (
    <>
      <button aria-haspopup="dialog" onClick={() => setOpen(true)}>
        <ListVideo />
        Manage episodes
      </button>
      {open &&
        createPortal(
          <Editor key={props.item.id} {...props} close={() => setOpen(false)} />,
          document.body
        )}
    </>
  )
}

function Editor({ request, item, close }: Props & { close: () => void }) {
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  const cache = useQueryClient()
  const [selected, select] = useState<number>()
  const [adding, setAdding] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const base = 'tvshows/' + item.id
  const query = useQuery({
    queryKey: ['episode-editor', item.id],
    queryFn: ({ signal }) => request<Show>(base, undefined, signal),
  })
  const seasons = query.data?.seasons ?? []
  const current =
    seasons.find((s) => s.seasonNumber === selected) ??
    seasons.find((s) => s.seasonNumber > 0) ??
    seasons[0]
  const number = current?.seasonNumber ?? 1
  const episodes = current?.episodes ?? []
  const manual = query.data && !query.data.tmdbId
  const form = manual && (adding || !seasons.length)
  const all = episodes.every((e) => e.requested)
  function reset() {
    setError('')
    setNotice('')
  }
  async function update(path: string, body: object, created?: number, method?: 'DELETE') {
    if (busy) return
    reset()
    setBusy(true)
    try {
      await request(base + path, body, undefined, method)
      if (method === 'DELETE') setNotice('Episode removed.')
      if (created !== undefined) {
        select(created)
        setAdding(false)
        setNotice('Added episodes. Match files in Manage → Imports.')
      }
      await Promise.all([
        query.refetch(),
        cache.invalidateQueries({ queryKey: ['library'] }),
        cache.invalidateQueries({ queryKey: ['imports', 'targets'] }),
      ])
    } catch (err) {
      setError((err as Error).message)
    } finally {
      setBusy(false)
    }
  }
  function remove(ep: Episode) {
    const title = ep.title || 'Untitled'
    if (
      window.confirm(
        `Remove “${title}” (S${number} E${ep.episodeNumber}) from ${item.title} for everyone? This cannot be undone.`
      )
    ) {
      void update('/episodes/' + ep.id, { confirm: true }, undefined, 'DELETE')
    }
  }
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const fields = new FormData(event.currentTarget)
    const n = Number(fields.get('season'))
    const firstEpisode = Number(fields.get('first'))
    const titles = String(fields.get('titles') ?? '')
      .trim()
      .split('\n')
      .map((s) => s.trim())
    await update(
      '/season/' + n + '/episodes',
      { titles, firstEpisode, requested: fields.has('requested') },
      n
    )
  }
  return (
    <dialog ref={ref} className="episode-editor" aria-label="Manage episodes" onCancel={close}>
      <header>
        <h2>{item.title}</h2>
        <button className="icon" aria-label="Close episode manager" onClick={close}>
          <X />
        </button>
      </header>
      {query.isLoading && <p role="status">Loading episodes…</p>}
      {(error || query.error) && <p role="alert">{error || query.error?.message}</p>}
      {notice && <p role="status">{notice}</p>}
      {form ? (
        <form onSubmit={submit}>
          <h2>Add episodes</h2>
          <p>Use an existing season number or enter a new one. Season 0 is for specials.</p>
          <div className="episode-fields">
            <label>
              Season
              <input
                name="season"
                type="number"
                defaultValue={number}
                min={0}
                max={999}
                required
                onChange={(event) => {
                  const entries =
                    seasons.find((s) => s.seasonNumber === Number(event.target.value))?.episodes ??
                    []
                  const input = event.currentTarget.form?.elements.namedItem('first')
                  if (input instanceof HTMLInputElement)
                    input.value = String((entries.at(-1)?.episodeNumber ?? 0) + 1)
                }}
              />
            </label>
            <label>
              First episode
              <input
                name="first"
                type="number"
                defaultValue={(episodes.at(-1)?.episodeNumber ?? 0) + 1}
                min={1}
                max={9999}
                required
              />
            </label>
          </div>
          <label>
            Titles in order, one per line
            <textarea name="titles" placeholder={'Pilot\nHome'} rows={6} required />
          </label>
          <label className="episode-check">
            <input name="requested" type="checkbox" />
            Request these episodes for download
          </label>
          <div className="episode-controls">
            {seasons.length > 0 && (
              <button
                type="button"
                disabled={busy}
                onClick={() => {
                  reset()
                  setAdding(false)
                }}
              >
                Cancel
              </button>
            )}
            <button type="submit" className="primary" disabled={busy}>
              <Plus />
              Add episodes
            </button>
          </div>
        </form>
      ) : (
        query.data && (
          <>
            <div className="episode-controls">
              {current && (
                <select
                  aria-label="Season"
                  disabled={busy}
                  value={number}
                  onChange={(e) => {
                    select(Number(e.target.value))
                    reset()
                  }}
                >
                  {seasons.map((s) => (
                    <option key={s.seasonNumber} value={s.seasonNumber}>
                      {s.seasonNumber ? 'Season ' + s.seasonNumber : 'Specials'} ·{' '}
                      {s.episodes.length} episodes
                    </option>
                  ))}
                </select>
              )}
              {manual && (
                <button
                  disabled={busy}
                  onClick={() => {
                    reset()
                    setAdding(true)
                  }}
                >
                  <Plus />
                  Add episodes
                </button>
              )}
              {episodes.length > 0 && (
                <button
                  disabled={busy}
                  onClick={() => update('/season/' + number + '/request', { requested: !all })}
                >
                  {all ? 'Unrequest season' : 'Request season'}
                </button>
              )}
            </div>
            <p>
              {episodes.length
                ? 'Changes affect the shared library. Removing a request keeps files and active downloads.'
                : 'No episodes in this season.'}
            </p>
            <ul>
              {episodes.map((ep) => (
                <li key={ep.id}>
                  <span>{ep.episodeNumber}</span>
                  <div>
                    {ep.title || 'Untitled'}
                    <small>
                      {ep.hasFile ? 'Available' : ep.downloading ? 'Downloading' : 'Missing'}
                    </small>
                  </div>
                  <button
                    aria-pressed={ep.requested}
                    disabled={busy}
                    onClick={() =>
                      update('/episodes/' + ep.id + '/request', { requested: !ep.requested })
                    }
                  >
                    {ep.requested ? 'Unrequest' : 'Request'}
                  </button>
                  {manual &&
                    !ep.requested &&
                    !ep.hasFile &&
                    !ep.episodeFileId &&
                    !ep.downloading && (
                      <button
                        className="icon episode-remove"
                        disabled={busy}
                        title="Remove episode"
                        aria-label={'Remove episode ' + ep.episodeNumber}
                        onClick={() => remove(ep)}
                      >
                        <Trash2 />
                      </button>
                    )}
                </li>
              ))}
            </ul>
          </>
        )
      )}
    </dialog>
  )
}
