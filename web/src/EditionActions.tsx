import {
  useContext,
  useLayoutEffect,
  useRef,
  useState,
  type FormEvent,
  type ReactNode,
} from 'react'
import { createPortal } from 'react-dom'
import { Headphones, Layers, Plus, RefreshCw, Search, Sparkles, Trash2, X } from 'lucide-react'
import type { Api } from './api'
import type { ItemDetail, Section } from './types'
import { isSeries } from './kinds'
import { RefreshShow } from './TvRemoval'
import './tv-actions.css'

type Props = { request: Api; item: ItemDetail; section: Section; refresh: () => void }

/** Actions for media beyond films, shows, albums and ebooks. */
export default function EditionActions(props: Props) {
  const { item, section } = props
  if (section === 'authors' && isSeries(item.kind))
    return (
      <Dialog
        icon={<Layers />}
        label={item.kind === 'manga' ? 'Manage volumes' : 'Manage issues'}
        title={item.title}
      >
        {(close) => <Issues {...props} close={close} />}
      </Dialog>
    )
  if (section === 'books' && item.kind === 'ebook') return <AddAudiobook {...props} />
  if (section === 'tvshows')
    return (
      <Dialog icon={<Sparkles />} label="Anime matching" title={item.title}>
        {(close) => <Anime {...props} close={close} />}
      </Dialog>
    )
  return null
}

function Dialog({
  icon,
  label,
  title,
  children,
}: {
  icon: ReactNode
  label: string
  title: string
  children: (close: () => void) => ReactNode
}) {
  const [open, setOpen] = useState(false)
  return (
    <>
      <button aria-haspopup="dialog" onClick={() => setOpen(true)}>
        {icon}
        {label}
      </button>
      {open &&
        createPortal(
          <Modal label={label} title={title} close={() => setOpen(false)}>
            {children(() => setOpen(false))}
          </Modal>,
          document.body
        )}
    </>
  )
}
function Modal({
  label,
  title,
  close,
  children,
}: {
  label: string
  title: string
  close: () => void
  children: ReactNode
}) {
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  return (
    <dialog ref={ref} className="episode-editor" aria-label={label} onCancel={close}>
      <header>
        <h2>{title}</h2>
        <button className="icon" aria-label={'Close ' + label.toLowerCase()} onClick={close}>
          <X />
        </button>
      </header>
      {children}
    </dialog>
  )
}

function useTask() {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  async function run(task: () => Promise<string | void>) {
    if (busy) return
    setBusy(true)
    setError('')
    setNotice('')
    try {
      setNotice((await task()) ?? '')
    } catch (err) {
      setError((err as Error).message)
    } finally {
      setBusy(false)
    }
  }
  const status = (
    <>
      {error && <p role="alert">{error}</p>}
      {notice && <p role="status">{notice}</p>}
    </>
  )
  return { busy, run, status }
}

type Offer = { issue: string; title: string; releases: number }
const examples: Record<string, string> = {
  comic: '1-12, 15',
  manga: '1-12 or c1100',
  magazine: '2026-12, 2026-12-24 or 52/2026',
}
function added(count: number) {
  return count ? count + ' added.' : 'No new issues.'
}

function Issues({ request, item, refresh, close }: Props & { close: () => void }) {
  const reload = useContext(RefreshShow)
  const { busy, run, status } = useTask()
  const [offers, setOffers] = useState<{ issues: Offer[]; skipped: string[] }>()
  const [selected, setSelected] = useState<string[]>([])
  const base = 'editions/series/' + item.id
  const removable = !item.rows?.some((row) => row.available || row.requested)
  function changed() {
    reload()
    refresh()
  }
  async function add(issues: string, requested: boolean) {
    const reply = await request<{ added: number }>(base + '/issues', { issues, requested })
    changed()
    return added(reply.added)
  }
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = event.currentTarget
    const fields = new FormData(form)
    void run(async () => {
      const message = await add(String(fields.get('issues')), fields.has('requested'))
      form.reset()
      return message
    })
  }
  function find() {
    void run(async () => {
      const reply = await request<{ issues: Offer[]; sources: number; skippedIndexers: string[] }>(
        'authors/' + item.id + '/issues/available'
      )
      if (!reply.sources) throw new Error('Add an indexer in Settings first.')
      setOffers({ issues: reply.issues, skipped: reply.skippedIndexers })
      setSelected([])
    })
  }
  return (
    <>
      {status}
      <form onSubmit={submit}>
        <label>
          Add {item.kind === 'manga' ? 'volumes or chapters' : 'issues'}
          <input
            name="issues"
            required
            autoComplete="off"
            placeholder={examples[item.kind ?? 'comic']}
          />
        </label>
        <label className="episode-check">
          <input name="requested" type="checkbox" defaultChecked />
          Request for download
        </label>
        <div className="episode-controls">
          <button className="primary" disabled={busy}>
            <Plus />
            Add
          </button>
          <button type="button" disabled={busy} onClick={find}>
            <Search />
            {busy ? 'Working…' : 'Find on indexers'}
          </button>
          {item.providerLinked && (
            <button
              type="button"
              disabled={busy}
              onClick={() =>
                void run(async () => {
                  const reply = await request<{ added: number }>(base + '/refresh', {})
                  changed()
                  return added(reply.added)
                })
              }
            >
              <RefreshCw />
              Refresh list
            </button>
          )}
        </div>
      </form>
      {offers && (
        <>
          {!!offers.skipped.length && (
            <p role="alert">No answer from {offers.skipped.join(', ')}.</p>
          )}
          {offers.issues.length ? (
            <>
              <ul>
                {offers.issues.map((offer) => (
                  <li key={offer.issue}>
                    <label className="episode-check">
                      <input
                        type="checkbox"
                        checked={selected.includes(offer.issue)}
                        onChange={() =>
                          setSelected((all) =>
                            all.includes(offer.issue)
                              ? all.filter((issue) => issue !== offer.issue)
                              : [...all, offer.issue]
                          )
                        }
                      />
                      {offer.title}
                    </label>
                    <small>
                      {offer.releases} {offer.releases === 1 ? 'release' : 'releases'}
                    </small>
                  </li>
                ))}
              </ul>
              <button
                className="primary"
                disabled={busy || !selected.length}
                onClick={() =>
                  void run(async () => {
                    const message = await add(selected.join('\n'), true)
                    setOffers({
                      ...offers,
                      issues: offers.issues.filter((offer) => !selected.includes(offer.issue)),
                    })
                    setSelected([])
                    return message
                  })
                }
              >
                <Plus />
                Request {selected.length || ''} selected
              </button>
            </>
          ) : (
            <p>No further issues found. The series title must match the release names.</p>
          )}
        </>
      )}
      {removable && (
        <div className="episode-controls episode-danger">
          <button
            disabled={busy}
            onClick={() => {
              if (!window.confirm('Remove “' + item.title + '” and its issues for everyone?'))
                return
              void run(async () => {
                await request(base, { confirm: true }, undefined, 'DELETE')
                close()
                location.hash = '/authors'
                refresh()
              })
            }}
          >
            <Trash2 />
            Remove series
          </button>
        </div>
      )}
    </>
  )
}

function AddAudiobook({ request, item, refresh }: Props) {
  const { busy, run, status } = useTask()
  return (
    <>
      <button
        disabled={busy}
        onClick={() =>
          void run(async () => {
            const { id } = await request<{ id: string }>('editions/audiobooks', { bookId: item.id })
            refresh()
            location.hash = '/books/' + id
          })
        }
      >
        <Headphones />
        Request audiobook
      </button>
      {status}
    </>
  )
}

function Anime({ request, item, refresh, close }: Props & { close: () => void }) {
  const reload = useContext(RefreshShow)
  const { busy, run, status } = useTask()
  const [anime, setAnime] = useState(item.seriesType === 'anime')
  const [titles, setTitles] = useState((item.alternateTitles ?? []).join('\n'))
  const initial = (item.alternateTitles ?? []).join('\n')
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault()
        void run(async () => {
          await request(
            'tvshows/' + item.id + '/series-type',
            {
              seriesType: anime ? 'anime' : 'standard',
              // Unchanged names let the server look them up on TMDB.
              ...(titles !== initial && {
                alternateTitles: titles
                  .split('\n')
                  .map((title) => title.trim())
                  .filter(Boolean),
              }),
            },
            undefined,
            'PUT'
          )
          reload()
          refresh()
          close()
        })
      }}
    >
      <p>
        Anime releases often count episodes across all seasons and use the Japanese title, such as
        “[Group] Title - 1071”.
      </p>
      <label className="episode-check">
        <input type="checkbox" checked={anime} onChange={(e) => setAnime(e.target.checked)} />
        Match releases as anime
      </label>
      {anime && (
        <label>
          Other titles, one per line
          <textarea
            rows={4}
            value={titles}
            placeholder="Shingeki no Kyojin"
            onChange={(e) => setTitles(e.target.value)}
          />
        </label>
      )}
      {status}
      <div className="episode-controls">
        <button className="primary" disabled={busy}>
          {busy ? 'Saving…' : 'Save'}
        </button>
      </div>
    </form>
  )
}
