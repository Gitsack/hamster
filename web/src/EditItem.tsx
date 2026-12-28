import { useId, useLayoutEffect, useRef, useState, type FormEvent } from 'react'
import { createPortal } from 'react-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowRight, FolderInput, FolderOpen, TriangleAlert, X } from 'lucide-react'
import type { Api } from './api'
import type { ItemDetail, Section, TitleSettings } from './types'
import { ItemTags } from './Tags'
import { fileSize } from './FileRow'
import './edit-item.css'

type Choice = { id: string; name: string; path?: string; mediaType: string | null }
type Props = {
  request: Api
  item: ItemDetail
  section: Section
  close: () => void
  refresh: () => void
}

const owners: Section[] = ['movies', 'tvshows', 'artists', 'authors']
const follow: Record<Section, string> = {
  movies: 'Look for this movie and better releases.',
  tvshows: 'Look for new and missing episodes.',
  artists: 'Add new releases by this artist.',
  authors: 'Add new books by this author.',
  albums: '',
  books: '',
}

function count(n: number, noun: string) {
  return n.toLocaleString() + ' ' + noun + (n === 1 ? '' : 's')
}

/** Settings of a title: follow, quality profile, library folder and tags. */
export default function EditItem(props: Props) {
  const { item, section, close } = props
  const dialog = useRef<HTMLDialogElement>(null)
  const heading = useId()
  const [busy, setBusy] = useState(false)
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])
  return createPortal(
    <dialog
      className="edit-item"
      ref={dialog}
      aria-labelledby={heading}
      onCancel={(e) => {
        e.preventDefault()
        e.stopPropagation()
        close()
      }}
    >
      <header>
        <div>
          <h2 id={heading}>Edit</h2>
          <p>{item.title}</p>
        </div>
        <button type="button" className="icon" aria-label="Close" onClick={close}>
          <X />
        </button>
      </header>
      {owners.includes(section) ? (
        <OwnerForm {...props} busy={busy} setBusy={setBusy} />
      ) : (
        <PartForm {...props} busy={busy} setBusy={setBusy} />
      )}
    </dialog>,
    document.body
  )
}

type FormProps = Props & { busy: boolean; setBusy: (busy: boolean) => void }

function Tags({ request, item, section }: Pick<Props, 'request' | 'item' | 'section'>) {
  return (
    <div className="edit-field edit-tags">
      <span>Tags</span>
      <ItemTags request={request} writable item={item} section={section} />
      <small className="tags-saved">Tags save as you change them.</small>
      <small className="tags-none">
        No tags yet. Create them in <a href="#/tools/tags">Settings → Tags</a>.
      </small>
    </div>
  )
}

/** Albums and books take their profile and folder from the artist or author. */
function PartForm({ request, item, section, close, refresh, busy, setBusy }: FormProps) {
  const [requested, setRequested] = useState(item.requested)
  const [error, setError] = useState('')
  const creator = item.creator
  async function save(e: FormEvent) {
    e.preventDefault()
    if (busy) return
    if (requested === item.requested) return close()
    setBusy(true)
    setError('')
    try {
      await request(section + '/' + item.id, { requested }, undefined, 'PUT')
      refresh()
      close()
    } catch (err) {
      setError((err as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <form onSubmit={save}>
      <label className="edit-toggle">
        <input
          type="checkbox"
          checked={requested}
          disabled={busy}
          onChange={(e) => setRequested(e.target.checked)}
        />
        <span>
          Requested for library
          <small>Search for a release of this {section === 'albums' ? 'album' : 'book'}.</small>
        </span>
      </label>
      <Tags request={request} item={item} section={section} />
      {creator && (
        <p className="edit-inherit">
          Quality profile and folder are set on{' '}
          <a href={'#/' + creator.section + '/' + creator.id} onClick={close}>
            {creator.title}
          </a>
          .
        </p>
      )}
      {error && <p role="alert">{error}</p>}
      <footer>
        <button type="button" disabled={busy} onClick={close}>
          Cancel
        </button>
        <button className="primary" disabled={busy}>
          {busy ? 'Saving…' : 'Save'}
        </button>
      </footer>
    </form>
  )
}

function OwnerForm({ request, item, section, close, refresh, busy, setBusy }: FormProps) {
  const cache = useQueryClient()
  const path = section + '/' + item.id + '/settings'
  const settings = useQuery({
    queryKey: ['title-settings', path],
    queryFn: ({ signal }) => request<TitleSettings>(path, undefined, signal),
    staleTime: 0,
  })
  const options = useQuery({
    queryKey: ['discovery-options'],
    queryFn: ({ signal }) =>
      Promise.all(
        ['rootfolders', 'qualityprofiles'].map((p) => request<Choice[]>(p, undefined, signal))
      ),
    staleTime: 0,
  })
  const media = settings.data?.mediaType
  const [roots = [], profiles = []] = (options.data ?? []).map((rows) =>
    rows.filter((r) => !r.mediaType || r.mediaType === media)
  )
  const [draft, setDraft] = useState<{ monitored?: boolean; profile?: string; root?: string }>({})
  const [move, setMove] = useState<NonNullable<TitleSettings['move']>>()
  const [error, setError] = useState('')
  const current = settings.data
  const monitored = draft.monitored ?? current?.monitored ?? false
  const profile = draft.profile ?? current?.qualityProfileId ?? ''
  const root = draft.root ?? current?.rootFolderId ?? ''
  const folderName = (id?: string | null) => roots.find((r) => r.id === id)?.name

  function changes() {
    if (!current) return {}
    return {
      ...(monitored !== current.monitored && { monitored }),
      ...(profile && profile !== current.qualityProfileId && { qualityProfileId: profile }),
      ...(root && root !== current.rootFolderId && { rootFolderId: root }),
    }
  }

  async function submit(moveFiles?: boolean) {
    const body = changes()
    if (!Object.keys(body).length) return close()
    setBusy(true)
    setError('')
    try {
      if ('rootFolderId' in body && moveFiles === undefined) {
        // Ask first. The answer decides where Hamster looks for every file.
        const preview = await request<TitleSettings>(
          path + '?rootFolderId=' + encodeURIComponent(root)
        )
        if (!preview.move) throw new Error('Could not check the files. Try again.')
        setMove(preview.move)
        return
      }
      const saved = await request<{ kept?: string[] }>(
        path,
        { ...body, ...(moveFiles !== undefined && { moveFiles }) },
        undefined,
        'PUT'
      )
      void cache.invalidateQueries({ queryKey: ['title-settings', path] })
      for (const key of ['metadata', 'imports', 'media-links', 'movie-versions', 'tags'])
        void cache.invalidateQueries({ queryKey: [key] })
      refresh()
      // Originals that could not be removed safely stay: say so instead of closing.
      if (saved?.kept?.length) {
        setError(
          'Moved. ' +
            count(saved.kept.length, 'original') +
            ' stayed in the old folder because they could not be removed safely: ' +
            saved.kept.join(', ')
        )
        return
      }
      close()
    } catch (err) {
      setError((err as Error).message)
    } finally {
      setBusy(false)
    }
  }

  if (move) {
    const from =
      current?.rootFolderPath ?? folderName(current?.rootFolderId) ?? 'the current folder'
    const blocked = !!move.unavailable || !!move.conflicts?.length
    return (
      <div className="edit-move" role="group" aria-label="Move files">
        <h3>
          {move.files
            ? 'Move ' + count(move.files, 'file') + ' (' + fileSize(move.bytes ?? 0) + ')?'
            : 'Change the library folder?'}
        </h3>
        <div className="edit-route">
          <code>{from}</code>
          <ArrowRight aria-label="to" />
          <code>{move.to}</code>
        </div>
        {!!move.missing && <p>{count(move.missing, 'file')} could not be found on disk.</p>}
        {move.copy && !move.unavailable && !!move.files && (
          <p>
            The new folder is on another disk, so the files are copied first and the originals
            removed once the copy is saved. {fileSize(move.free ?? 0)} free.
          </p>
        )}
        {(move.unavailable || !!move.conflicts?.length) && (
          <div className="edit-warning">
            <TriangleAlert />
            <div>
              {move.unavailable ??
                'These files already exist in the new folder or belong to another title. Hamster never replaces or reuses them: move or remove them first, or keep the files where they are.'}
              {!!move.conflicts?.length && (
                <ul aria-label="Conflicting files">
                  {move.conflicts.map((c) => (
                    <li key={c}>
                      <code>{c}</code>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          </div>
        )}
        <div className="edit-choices">
          <button
            type="button"
            className="primary"
            disabled={busy || blocked}
            onClick={() => void submit(true)}
          >
            <FolderInput />
            {busy ? 'Moving…' : 'Move files'}
          </button>
          {busy && (
            <p className="edit-keep" role="status">
              You can close this window. The move keeps running and the title updates when it
              finishes.
            </p>
          )}
          <button type="button" disabled={busy} onClick={() => void submit(false)}>
            <FolderOpen />
            Keep files where they are
          </button>
          <p className="edit-keep">
            Keeping them means Hamster looks for every file under <code>{move.to}</code>. Choose
            this only if you already moved them yourself.
          </p>
        </div>
        {error && <p role="alert">{error}</p>}
        <footer>
          <button type="button" disabled={busy} onClick={() => setMove(undefined)}>
            Cancel
          </button>
        </footer>
      </div>
    )
  }

  const loading = settings.isLoading || options.isLoading
  const failure = settings.error ?? options.error
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault()
        if (!busy) void submit()
      }}
    >
      {failure ? (
        <p role="alert">{failure.message}</p>
      ) : loading ? (
        <p role="status">Loading settings…</p>
      ) : (
        <>
          <label className="edit-toggle">
            <input
              type="checkbox"
              checked={monitored}
              disabled={busy}
              onChange={(e) => setDraft({ ...draft, monitored: e.target.checked })}
            />
            <span>
              Follow
              <small>{follow[section]}</small>
            </span>
          </label>
          <label className="edit-field">
            <span>Quality profile</span>
            <select
              value={profile}
              disabled={busy}
              onChange={(e) => setDraft({ ...draft, profile: e.target.value })}
            >
              {!current?.qualityProfileId && <option value="">None</option>}
              {profiles.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>
          <label className="edit-field">
            <span>Library folder</span>
            <select
              value={root}
              disabled={busy}
              onChange={(e) => setDraft({ ...draft, root: e.target.value })}
            >
              {!current?.rootFolderId && <option value="">None</option>}
              {roots.map((r) => (
                <option key={r.id} value={r.id}>
                  {r.name}
                </option>
              ))}
            </select>
            {!!current?.files && (
              <small>
                {count(current.files, 'file')} · {fileSize(current.bytes)}
                {current.rootFolderPath && (
                  <>
                    {' '}
                    in <code>{current.rootFolderPath}</code>
                  </>
                )}
              </small>
            )}
          </label>
          <Tags request={request} item={item} section={section} />
        </>
      )}
      {error && <p role="alert">{error}</p>}
      <footer>
        <button type="button" disabled={busy} onClick={close}>
          Cancel
        </button>
        <button className="primary" disabled={busy || loading || !!failure}>
          {busy ? 'Saving…' : 'Save'}
        </button>
      </footer>
    </form>
  )
}
