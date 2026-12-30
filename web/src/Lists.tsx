import { useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Plus, Pencil, Trash2 } from 'lucide-react'
import type { Api } from './api'
import { TimeAgo } from './TimeAgo'
import { DeferredMovies, type Deferred } from './DeferredMovies'
import { HeldMovies, type Held } from './HeldMovies'
import './lists.css'

type Config = {
  id: string
  name: string
  type: 'imdb_list' | 'simkl_watchlist'
  mediaType: 'movies' | 'tv'
  settings: { imdbListId?: string }
  rootFolderId?: string
  qualityProfileId?: string
  enabled: boolean
  autoAdd: boolean
  lastSyncedAt?: string
}
type Option = { id: string; name: string; path?: string; mediaType?: string }
type Result = {
  listId: string
  listName?: string
  itemsFound: number
  itemsAdded: number
  itemsExisting: number
  preview: boolean
  sample?: string[]
  errors: string[]
  held?: Held[]
  deferred?: Deferred[]
  deferredReason?: string | null
}
type Props = { request: Api; writable: boolean }
const endpoint = 'import-lists'
const choice = (s: Config['mediaType']) => (s === 'movies' ? 'Movies' : 'TV shows')

export default function Lists({ request, writable }: Props) {
  const cache = useQueryClient()
  const lists = useQuery({
    queryKey: [endpoint],
    queryFn: ({ signal }) => request<Config[]>(endpoint, undefined, signal),
  })
  const [editing, setEditing] = useState<Config | null | undefined>()
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [results, setResults] = useState<Result[]>([])
  const [files, setFiles] = useState<Record<string, File | undefined>>({})
  async function run(task: () => Promise<Result[]>) {
    setError('')
    setBusy(true)
    setResults([])
    try {
      setResults(await task())
      await Promise.all([lists.refetch(), cache.invalidateQueries({ queryKey: ['library'] })])
    } catch (e) {
      setError(e instanceof Error ? e.message : 'List operation failed.')
    } finally {
      setBusy(false)
    }
  }
  function sync(list: Config, preview: boolean) {
    if (
      !preview &&
      !window.confirm(
        'Request up to 500 new titles from “' + list.name + '”? Existing titles are kept.'
      )
    )
      return
    const file = files[list.id]
    void run(async () => {
      if (file && file.size > 200 * 1024) throw new Error('Choose a CSV file smaller than 200 KiB.')
      const csv = list.type === 'imdb_list' ? await file?.text() : undefined
      return [await request<Result>(endpoint + '/' + list.id + '/sync', { preview, csv })]
    })
  }
  function syncAll() {
    if (
      !window.confirm(
        'Sync every enabled list using its provider? Lists configured to add titles will request them. Local CSV files are excluded.'
      )
    )
      return
    void run(async () => (await request<{ results: Result[] }>(endpoint + '/sync-all', {})).results)
  }
  function remove(row: Config) {
    if (!window.confirm('Delete “' + row.name + '”? Titles in your library will be kept.')) return
    void run(async () => {
      await request(endpoint + '/' + row.id, undefined, undefined, 'DELETE')
      return []
    })
  }
  function save(data: object) {
    void run(async () => {
      await request(
        endpoint + (editing ? '/' + editing.id : ''),
        data,
        undefined,
        editing ? 'PUT' : 'POST'
      )
      setEditing(undefined)
      setFiles({})
      return []
    })
  }
  return (
    <section className="import-lists">
      <div className="il-actions">
        <h1>Import lists</h1>
        {writable && editing === undefined && (
          <>
            {lists.data?.some((row) => row.enabled) && (
              <button disabled={busy} onClick={syncAll}>
                Sync enabled lists
              </button>
            )}
            <button
              className="primary"
              disabled={busy}
              onClick={() => {
                setEditing(null)
                setError('')
              }}
            >
              <Plus />
              Add list
            </button>
          </>
        )}
      </div>
      <p>
        Run a sync manually to check an IMDb list or the last saved Simkl watchlist. Lists never run
        on a schedule here.
      </p>
      {lists.error && <p role="alert">{lists.error.message}</p>}
      {error && <p role="alert">{error}</p>}
      {busy && <p role="status">Working…</p>}
      {editing !== undefined ? (
        <ListForm
          row={editing}
          request={request}
          save={save}
          busy={busy}
          cancel={() => {
            setFiles({})
            setEditing(undefined)
            setError('')
          }}
        />
      ) : (
        <>
          {results.map((r) => (
            <div key={r.listId} className="il-result" role="status">
              <strong>
                {r.listName ?? lists.data?.find((item) => item.id === r.listId)?.name}
              </strong>
              {r.errors.length ? (
                <p role="alert">{r.errors.join(' ')}</p>
              ) : (
                <>
                  <p>
                    {r.itemsFound} matching ·{' '}
                    {r.preview
                      ? 'Preview only'
                      : r.itemsAdded + ' added · ' + r.itemsExisting + ' already in library'}
                    {!!r.deferred?.length && ` · ${r.deferred.length} left for later`}
                  </p>
                  <small>{r.sample?.join(' · ')}</small>
                  {!!r.deferred?.length && (
                    <DeferredMovies
                      movies={r.deferred}
                      reason={r.deferredReason}
                      csv={!!files[r.listId]}
                    />
                  )}
                  {!!r.held?.length && <HeldMovies movies={r.held} />}
                </>
              )}
            </div>
          ))}
          {lists.isPending ? (
            <p>Loading lists…</p>
          ) : lists.data?.length === 0 ? (
            <p>No lists configured.</p>
          ) : (
            lists.data?.map((row) => (
              <article key={row.id}>
                <div className="il-actions">
                  <h2>{row.name}</h2>
                  {writable && (
                    <>
                      <button
                        disabled={busy}
                        onClick={() => {
                          setEditing(row)
                          setError('')
                        }}
                      >
                        <Pencil />
                        Edit
                      </button>
                      <button
                        disabled={busy}
                        aria-label={'Delete ' + row.name}
                        onClick={() => remove(row)}
                      >
                        <Trash2 />
                      </button>
                    </>
                  )}
                </div>
                <p>
                  {row.type === 'imdb_list'
                    ? 'IMDb · ' + row.settings.imdbListId
                    : 'Simkl snapshot'}{' '}
                  · {choice(row.mediaType)} ·{' '}
                  {!row.enabled ? 'Disabled' : row.autoAdd ? 'Adds on sync' : 'Preview only'}
                </p>
                {row.lastSyncedAt && (
                  <small>
                    Last synced <TimeAgo date={row.lastSyncedAt} />
                  </small>
                )}
                {writable && row.enabled && (
                  <div className="il-actions">
                    {row.type === 'imdb_list' && (
                      <label>
                        Optional IMDb CSV
                        <input
                          type="file"
                          accept=".csv,text/csv"
                          onChange={(e) => setFiles({ ...files, [row.id]: e.target.files?.[0] })}
                        />
                      </label>
                    )}
                    <button disabled={busy} onClick={() => sync(row, true)}>
                      Preview
                    </button>
                    {row.autoAdd && (
                      <button disabled={busy} className="primary" onClick={() => sync(row, false)}>
                        Sync list
                      </button>
                    )}
                  </div>
                )}
              </article>
            ))
          )}
        </>
      )}
    </section>
  )
}

function ListForm({
  row,
  request,
  save,
  busy,
  cancel,
}: {
  row: Config | null
  request: Api
  save: (data: object) => void
  busy: boolean
  cancel: () => void
}) {
  const folders = useQuery({
    queryKey: ['admin', 'rootfolders'],
    queryFn: ({ signal }) => request<Option[]>('rootfolders', undefined, signal),
  })
  const profiles = useQuery({
    queryKey: ['admin', 'qualityprofiles'],
    queryFn: ({ signal }) => request<Option[]>('qualityprofiles', undefined, signal),
  })
  const [provider, setProvider] = useState<string>(row?.type ?? 'imdb_list')
  const [media, setMedia] = useState<string>(row?.mediaType ?? 'movies')
  const [add, setAdd] = useState(row?.autoAdd ?? false)
  const compatible = (option: Option) => !option.mediaType || option.mediaType === media
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = new FormData(event.currentTarget)
    save({
      name: form.get('name'),
      type: provider,
      mediaType: media,
      settings: provider === 'imdb_list' ? { imdbListId: form.get('imdbListId') } : {},
      rootFolderId: form.get('folder') || null,
      qualityProfileId: form.get('profile') || null,
      autoAdd: add,
      enabled: form.has('enabled'),
    })
  }
  return (
    <form onSubmit={submit}>
      <h2>{row ? 'Edit list' : 'New list'}</h2>
      <label>
        Name
        <input name="name" required maxLength={255} defaultValue={row?.name} />
      </label>
      <label>
        Source
        <select value={provider} onChange={(e) => setProvider(e.target.value)}>
          <option value="imdb_list">IMDb list</option>
          <option value="simkl_watchlist">Simkl snapshot</option>
        </select>
      </label>
      {provider === 'imdb_list' ? (
        <label>
          IMDb list ID or URL
          <input
            name="imdbListId"
            required
            placeholder="ls123456789"
            defaultValue={row?.settings.imdbListId}
          />
        </label>
      ) : (
        <small>
          Uses “Plan to watch” from the latest Simkl snapshot. Refresh it in Connections first.
        </small>
      )}
      <label>
        Library
        <select value={media} onChange={(e) => setMedia(e.target.value)}>
          <option value="movies">Movies</option>
          <option value="tv">TV shows</option>
        </select>
      </label>
      <label>
        Destination
        <select
          name="folder"
          key={'folder' + media}
          required={add}
          defaultValue={row?.rootFolderId ?? ''}
        >
          <option value="">Select folder</option>
          {folders.data?.filter(compatible).map((f) => (
            <option key={f.id} value={f.id}>
              {f.name} · {f.path}
            </option>
          ))}
        </select>
      </label>
      <label>
        Quality profile
        <select name="profile" key={'profile' + media} defaultValue={row?.qualityProfileId ?? ''}>
          <option value="">Library default</option>
          {profiles.data?.filter(compatible).map((f) => (
            <option key={f.id} value={f.id}>
              {f.name}
            </option>
          ))}
        </select>
      </label>
      <label>
        <input type="checkbox" name="enabled" defaultChecked={row?.enabled ?? true} />
        Enabled
      </label>
      <label>
        <input type="checkbox" checked={add} onChange={(e) => setAdd(e.target.checked)} />
        Add and request new titles when syncing
      </label>
      {(folders.error || profiles.error) && (
        <p role="alert">Could not load folders and profiles.</p>
      )}
      <div className="il-actions">
        <button type="button" disabled={busy} onClick={cancel}>
          Cancel
        </button>
        <button className="primary" disabled={busy || !folders.data || !profiles.data}>
          Save list
        </button>
      </div>
    </form>
  )
}
