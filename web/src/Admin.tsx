import { useLayoutEffect, useRef, useState, type FormEvent } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Cable,
  CircleCheck,
  CircleAlert,
  ChevronRight,
  Plus,
  Trash2,
  X,
  FolderOpen,
  Folder,
  ArrowUp,
} from 'lucide-react'
import type { Api } from './api'
import { clientNames } from './labels'
import './admin.css'

const tabs = {
  rootfolders: 'Folders',
  qualityprofiles: 'Quality profiles',
  indexers: 'Indexers',
  downloadclients: 'Download clients',
  users: 'Users',
  settings: 'Libraries',
}
type Page = keyof typeof tabs
type Props = { request: Api; writable: boolean }
const media = { movies: 'Movies', tv: 'TV shows', music: 'Music', books: 'Books' }
type Kind = keyof typeof media
type Item = { id: number; name: string; allowed: boolean }
type Data = {
  id?: string
  name?: string
  path?: string
  mediaType?: Kind | null
  enabledMediaTypes?: Kind[]
  hasTmdbApiKey?: boolean
  hasComicVineApiKey?: boolean
  tmdbManaged?: boolean
  comicVineManaged?: boolean
  items?: Item[]
  cutoff?: number
  upgradeAllowed?: boolean
  minSizeMb?: number | null
  maxSizeMb?: number | null
  minSizesMb?: Record<string, number>
  priority?: number
  enabled?: boolean
  type?: string
  url?: string
  host?: string
  port?: number
  useSsl?: boolean
  username?: string
  category?: string
  email?: string
  fullName?: string
  isAdmin?: boolean
}
const labels: Partial<Record<Page, string>> = {
  rootfolders: 'folder',
  qualityprofiles: 'profile',
  indexers: 'indexer',
  downloadclients: 'client',
  users: 'user',
}
const presets: Record<Kind, string[]> = {
  movies: [
    'Bluray 2160p',
    'Bluray 1080p',
    'Bluray 720p',
    'Web 2160p',
    'Web 1080p',
    'Web 720p',
    'HDTV 1080p',
    'HDTV 720p',
    'DVD',
  ],
  tv: [
    'Bluray 2160p',
    'Bluray 1080p',
    'Bluray 720p',
    'Web 2160p',
    'Web 1080p',
    'Web 720p',
    'HDTV 1080p',
    'HDTV 720p',
    'DVD',
  ],
  music: [
    'FLAC',
    'ALAC',
    'WAV',
    'MP3 320',
    'MP3 V0',
    'MP3 256',
    'MP3 192',
    'AAC 256',
    'OGG Vorbis',
  ],
  books: ['EPUB', 'PDF', 'MOBI', 'AZW3', 'CBZ', 'CBR', 'M4B', 'MP3', 'FLAC'],
}
const resolutions = ['2160p', '1080p', '720p', '480p'] as const
function summary(row: Data) {
  return (
    row.email ||
    row.path ||
    row.url ||
    (row.host
      ? row.host + ':' + row.port
      : row.items
        ? row.items
            .filter((i) => i.allowed)
            .map((i) => i.name)
            .join(' · ') || 'No formats selected'
        : row.type)
  )
}
export default function Admin({ request, writable, sections }: Props & { sections: Page[] }) {
  return (
    <div className="settings-view">
      {sections.map((page) => (
        <section key={page}>
          <Panel page={page} request={request} writable={writable} />
        </section>
      ))}
    </div>
  )
}

function ConnectionTest({ page, row, request }: { page: Page; row: Data; request: Api }) {
  const test = useMutation({
    mutationFn: () => request(page + '/test', { id: row.id }),
  })
  return (
    <>
      <button
        className="connection-check"
        aria-label={'Test connection to ' + row.name}
        title="Test saved connection"
        disabled={test.isPending}
        onClick={() => test.mutate()}
      >
        {test.isSuccess ? <CircleCheck /> : test.isError ? <CircleAlert /> : <Cable />}
        {test.isPending ? 'Testing…' : test.isSuccess ? 'Passed' : test.isError ? 'Retry' : 'Test'}
      </button>
      {test.isError && <p role="alert">{test.error.message}</p>}
      {test.isSuccess && (
        <span className="sr" role="status">
          Connected to {row.name}
        </span>
      )}
    </>
  )
}

function Panel({ page, request, writable }: Props & { page: Page }) {
  const cache = useQueryClient()
  const [search, setSearch] = useState('')
  const [state, setState] = useState('')
  const [revision, setRevision] = useState(0)
  const [editing, setEditing] = useState<Data | null>(null)
  const [notice, setNotice] = useState('')
  const query = useQuery({
    queryKey: ['admin', page],
    queryFn: async ({ signal }) =>
      page === 'settings'
        ? [await request<Data>(page, undefined, signal)]
        : request<Data[]>(page, undefined, signal),
    staleTime: 0,
  })
  const rows = query.data ?? []
  const connections = page === 'downloadclients' || page === 'indexers'
  const filtered = rows.filter((row) => {
    if (state && (state === 'enabled') !== row.enabled) return false
    const text = [row.name, row.fullName, row.type, row.category, row.mediaType, summary(row)]
      .join(' ')
      .toLowerCase()
    return search
      .trim()
      .toLowerCase()
      .split(/\s+/)
      .every((word) => text.includes(word))
  })
  const editable = writable
  function edit(row: Data) {
    setNotice('')
    setEditing(row)
  }
  return (
    <>
      <div className="settings-title">
        <h2>{tabs[page]}</h2>
        {editable && labels[page] && (
          <button className="primary" onClick={() => edit({})}>
            <Plus />
            Add {labels[page]}
          </button>
        )}
      </div>
      {(rows.length > 5 || search || state || (connections && rows.length > 1)) && (
        <div className="setting-filter">
          <input
            type="search"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            aria-label={'Filter ' + tabs[page].toLowerCase()}
            placeholder={connections ? 'Filter by name' : 'Filter ' + tabs[page].toLowerCase()}
          />
          {connections && (
            <select
              aria-label="Connection status"
              value={state}
              onChange={(e) => setState(e.target.value)}
            >
              <option value="">All ({rows.length})</option>
              <option value="enabled">Enabled ({rows.filter((row) => row.enabled).length})</option>
              <option value="disabled">
                Disabled ({rows.filter((row) => !row.enabled).length})
              </option>
            </select>
          )}
        </div>
      )}
      {notice && <p role="status">{notice}</p>}
      {query.isPending ? (
        <p>Loading…</p>
      ) : query.isError ? (
        <p role="alert">
          {query.error.message} <button onClick={() => query.refetch()}>Retry</button>
        </p>
      ) : !rows.length ? (
        <p>No {tabs[page].toLowerCase()} configured.</p>
      ) : !filtered.length ? (
        <p>
          No matches.{' '}
          <button
            onClick={() => {
              setSearch('')
              setState('')
            }}
          >
            Clear filters
          </button>
        </p>
      ) : (
        filtered.map((row) => {
          const title = row.fullName || row.name || row.email || 'Enabled libraries'
          const note = row.enabledMediaTypes?.map((k) => media[k]).join(' · ') || summary(row)
          const client = clientNames[row.type ?? '']
          const detail = connections
            ? [
                client || (row.type === 'prowlarr' ? 'Prowlarr' : 'Newznab'),
                note === row.type ? null : note,
                row.priority != null ? 'Priority\u00a0' + row.priority : '',
              ]
                .filter(Boolean)
                .join(' · ')
            : note
          const badge =
            page === 'users'
              ? row.isAdmin
                ? 'Administrator'
                : 'Member'
              : row.mediaType
                ? media[row.mediaType]
                : row.enabled == null
                  ? ''
                  : row.enabled
                    ? 'Enabled'
                    : 'Disabled'
          const line = (
            <>
              <span>
                <strong>{title}</strong>
                {title !== detail && <small>{detail}</small>}
              </span>
              <span data-enabled={row.enabled}>{badge}</span>
              {editable && <ChevronRight />}
            </>
          )
          const canTest =
            row.id &&
            ((page === 'indexers' && row.type === 'newznab') ||
              (page === 'downloadclients' && row.type !== 'rtorrent'))
          const link = page === 'indexers' && row.type === 'prowlarr'
          const control =
            editable && !link ? (
              <button key={row.id ?? page} className="setting-row" onClick={() => edit(row)}>
                {line}
              </button>
            ) : link ? (
              <a href="#/tools/prowlarr" className="setting-row">
                {line}
              </a>
            ) : (
              <div key={row.id ?? page} className="setting-row">
                {line}
              </div>
            )
          return (
            <div key={row.id ?? page} className="setting-record">
              {control}
              {editable && canTest && (
                <ConnectionTest key={revision} page={page} row={row} request={request} />
              )}
            </div>
          )
        })
      )}
      {page === 'users' && writable && query.isSuccess && (
        <NetworkAccess users={rows} request={request} />
      )}
      {editing && (
        <Editor
          row={editing}
          request={request}
          page={page}
          close={() => setEditing(null)}
          saved={(msg) => {
            setEditing(null)
            setNotice(msg)
            setRevision((value) => value + 1)
            if (page === 'settings') void cache.invalidateQueries({ queryKey: ['capabilities'] })
            if (page === 'rootfolders')
              void cache.invalidateQueries({ queryKey: ['system', 'health-summary'] })
            void query.refetch()
          }}
        />
      )}
    </>
  )
}

function Editor({
  row,
  page,
  request,
  close,
  saved,
}: {
  row: Data
  page: Page
  request: Api
  close: () => void
  saved: (msg: string) => void
}) {
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [confirm, setConfirm] = useState(false)
  const [kind, setKind] = useState<Kind | ''>(row.id ? (row.mediaType ?? '') : 'movies')
  const [type, setType] = useState(row.type ?? 'sabnzbd')
  const [items, setItems] = useState<Item[]>(
    row.items ?? presets.movies.map((name, i) => ({ id: i + 1, name, allowed: true }))
  )
  const isClient = page === 'downloadclients'
  const indexer = page === 'indexers'
  const profile = page === 'qualityprofiles'
  const video = profile && (!kind || kind === 'movies' || kind === 'tv')
  const general = page === 'settings'
  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const form = new FormData(e.currentTarget)
    const body: Record<string, unknown> = Object.fromEntries(form)
    if (page === 'users') {
      body.isAdmin = form.has('isAdmin')
      if (!body.password) delete body.password
    }
    if (general) body.enabledMediaTypes = form.getAll('enabledMediaTypes')
    if (profile || page === 'rootfolders') body.mediaType = kind || null
    if (profile) {
      body.items = items
      body.upgradeAllowed = form.has('upgradeAllowed')
      if (video) {
        body.minSizesMb = Object.fromEntries(
          resolutions.map((r) => [r, Number(form.get('minSize-' + r)) || null])
        )
        for (const r of resolutions) delete body['minSize-' + r]
      }
    }
    if (indexer || isClient) body.enabled = form.has('enabled')
    if (isClient) {
      body.type = type
      body.useSsl = form.has('useSsl')
    }
    for (const key of ['cutoff', 'priority', 'port'])
      if (form.has(key)) body[key] = Number(form.get(key))
    setError('')
    setBusy(true)
    try {
      await request(
        page + (row.id ? '/' + row.id : ''),
        confirm
          ? page === 'users'
            ? { confirmEmail: form.get('confirmEmail') }
            : undefined
          : body,
        undefined,
        confirm ? 'DELETE' : row.id || general ? 'PUT' : 'POST'
      )
      saved(confirm ? 'Removed.' : 'Changes saved.')
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not save changes.')
      setBusy(false)
    }
  }
  return (
    <dialog
      ref={ref}
      aria-labelledby="setting-title"
      onCancel={(e) => {
        e.stopPropagation()
        e.preventDefault()
        if (!busy) close()
      }}
    >
      <form className="setting-edit" onSubmit={submit}>
        <div className="settings-title">
          <h2 id="setting-title">
            {confirm
              ? 'Remove ' + labels[page]
              : general
                ? 'Enabled libraries'
                : (row.id ? 'Edit ' : 'Add ') + labels[page]}
          </h2>
          <button
            className="icon"
            aria-label="Close settings editor"
            type="button"
            disabled={busy}
            onClick={close}
          >
            <X />
          </button>
        </div>
        {confirm && page === 'users' ? (
          <>
            <p>
              This permanently removes the account, its API keys, preferences and recommendation
              history. Shared media stays in the library.
            </p>
            <label>
              <span>
                Type <strong>{row.email}</strong> to confirm
              </span>
              <input name="confirmEmail" required autoComplete="off" spellCheck={false} />
            </label>
          </>
        ) : confirm ? (
          <p>
            Remove <strong>{row.name}</strong> from Hamster? Files on disk will be kept.
          </p>
        ) : (
          <>
            {page === 'users' ? (
              <>
                <label>
                  Full name
                  <input
                    name="fullName"
                    autoComplete="off"
                    maxLength={255}
                    defaultValue={row.fullName ?? ''}
                  />
                </label>
                <label>
                  Email
                  <input
                    name="email"
                    autoComplete="off"
                    type="email"
                    required
                    maxLength={254}
                    defaultValue={row.email}
                  />
                </label>
                <label>
                  {row.id ? 'New password' : 'Password'}
                  <input
                    name="password"
                    autoComplete="new-password"
                    type="password"
                    minLength={12}
                    maxLength={1024}
                    required={!row.id}
                  />
                  <small>
                    Use at least 12 characters.
                    {row.id
                      ? ' Leave blank to keep the current password. Changing it ends existing sessions.'
                      : ''}
                  </small>
                </label>
                <label>
                  <input type="checkbox" name="isAdmin" defaultChecked={row.isAdmin ?? false} />
                  Administrator
                </label>
                <small>Administrators can manage users, libraries and connections.</small>
              </>
            ) : general ? (
              <fieldset>
                <legend>Libraries for this server</legend>
                <label>
                  TMDB API key
                  <input
                    name="tmdbApiKey"
                    type="password"
                    autoComplete="new-password"
                    maxLength={255}
                    disabled={row.tmdbManaged}
                    placeholder={
                      row.tmdbManaged
                        ? 'Configured by server'
                        : row.hasTmdbApiKey
                          ? 'Leave blank to keep current key'
                          : 'Optional'
                    }
                  />
                  <small>Used for movie and TV search, recommendations and trailers.</small>
                </label>
                <label>
                  ComicVine API key
                  <input
                    name="comicVineApiKey"
                    type="password"
                    autoComplete="new-password"
                    maxLength={255}
                    disabled={row.comicVineManaged}
                    placeholder={
                      row.comicVineManaged
                        ? 'Configured by server'
                        : row.hasComicVineApiKey
                          ? 'Leave blank to keep current key'
                          : 'Optional'
                    }
                  />
                  <small>Used to search comics and list their issues.</small>
                </label>
                {(Object.keys(media) as Kind[]).map((k) => (
                  <label key={k}>
                    <input
                      type="checkbox"
                      name="enabledMediaTypes"
                      value={k}
                      defaultChecked={row.enabledMediaTypes?.includes(k)}
                    />
                    {media[k]}
                  </label>
                ))}
              </fieldset>
            ) : (
              <label>
                Name
                <input name="name" required maxLength={255} defaultValue={row.name} />
              </label>
            )}
            {(page === 'rootfolders' || profile) && (
              <label>
                Library
                <select
                  value={kind}
                  onChange={(e) => {
                    const value = e.target.value as Kind | ''
                    setKind(value)
                    if (profile && !row.id)
                      setItems(
                        presets[value || 'movies'].map((name, i) => ({
                          id: i + 1,
                          name,
                          allowed: true,
                        }))
                      )
                  }}
                >
                  <option value="">All libraries</option>
                  {Object.entries(media).map(([v, n]) => (
                    <option key={v} value={v}>
                      {n}
                    </option>
                  ))}
                </select>
              </label>
            )}
            {page === 'rootfolders' && <FolderPicker request={request} initial={row.path ?? ''} />}
            {profile && (
              <>
                <fieldset>
                  <legend>Allowed formats</legend>
                  {items.map((item, i) => (
                    <label key={item.id}>
                      <input
                        type="checkbox"
                        checked={item.allowed}
                        onChange={() =>
                          setItems(
                            items.map((entry, j) =>
                              i === j ? { ...entry, allowed: !entry.allowed } : entry
                            )
                          )
                        }
                      />
                      {item.name}
                    </label>
                  ))}
                </fieldset>
                <label>
                  Stop upgrading at
                  <select name="cutoff" defaultValue={row.cutoff ?? 1}>
                    {!items.some((i) => i.id === (row.cutoff ?? 1)) && (
                      <option value={row.cutoff ?? 1}>Default</option>
                    )}
                    {items.map((i) => (
                      <option key={i.id} value={i.id}>
                        {i.name}
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  <input
                    type="checkbox"
                    name="upgradeAllowed"
                    defaultChecked={row.upgradeAllowed ?? true}
                  />
                  Allow upgrades
                </label>
                {video && (
                  <fieldset className="profile-sizes">
                    <legend>Smallest size in MB (optional)</legend>
                    {resolutions.map((r) => (
                      <label key={r}>
                        {r === '480p' ? '480p and DVD' : r}
                        <input
                          name={'minSize-' + r}
                          type="number"
                          inputMode="numeric"
                          min={1}
                          max={row.maxSizeMb || 1000000}
                          placeholder="No minimum"
                          defaultValue={row.minSizesMb?.[r] ?? ''}
                        />
                      </label>
                    ))}
                    <p>
                      Smaller releases are rejected in every search with this profile. Releases
                      without a stated size are not. 1,000 MB for a two-hour film is about 1.2
                      Mbps.
                      {row.minSizeMb
                        ? ` This profile also rejects everything below ${row.minSizeMb.toLocaleString()} MB.`
                        : ''}
                    </p>
                  </fieldset>
                )}
              </>
            )}
            {indexer && (
              <label>
                Base URL
                <input
                  type="url"
                  required
                  name="url"
                  defaultValue={row.url ?? ''}
                  placeholder="https://indexer.example.org"
                />
              </label>
            )}
            {isClient && (
              <>
                <label>
                  Client
                  <select
                    value={type}
                    onChange={(e) => setType(e.target.value)}
                    disabled={!!row.id}
                  >
                    {Object.entries(clientNames).map(([v, n]) => (
                      <option key={v} value={v}>
                        {n}
                      </option>
                    ))}
                  </select>
                </label>
                <label>
                  Host
                  <input
                    required
                    name="host"
                    defaultValue={row.host ?? ''}
                    placeholder="media-server"
                  />
                </label>
                <label>
                  Port
                  <input
                    required
                    name="port"
                    type="number"
                    min={1}
                    max={65535}
                    defaultValue={row.port}
                  />
                </label>
                <label>
                  <input type="checkbox" name="useSsl" defaultChecked={row.useSsl ?? false} />
                  Use HTTPS
                </label>
                <label>
                  Category
                  <input name="category" defaultValue={row.category ?? ''} />
                </label>
                {type !== 'sabnzbd' && (
                  <>
                    <label>
                      Username
                      <input name="username" defaultValue={row.username ?? ''} />
                    </label>
                    <label>
                      Password
                      <input type="password" autoComplete="new-password" name="password" />
                    </label>
                  </>
                )}
              </>
            )}
            {(isClient || indexer) && (
              <>
                {(indexer || type === 'sabnzbd') && (
                  <label>
                    API key
                    <input
                      name="apiKey"
                      type="password"
                      autoComplete="new-password"
                      required={!row.id && indexer}
                    />
                  </label>
                )}
                {row.id && (
                  <small>
                    Leave credentials blank to keep them. Re-enter them when changing the endpoint.
                  </small>
                )}
                <label>
                  Priority
                  <input
                    required
                    name="priority"
                    type="number"
                    min={0}
                    max={1000}
                    defaultValue={row.priority ?? (indexer ? 25 : 1)}
                  />
                </label>
                <label>
                  <input type="checkbox" name="enabled" defaultChecked={row.enabled ?? true} />
                  Enabled
                </label>
              </>
            )}
          </>
        )}
        {error && <p role="alert">{error}</p>}
        <div className="setting-actions">
          {row.id && (page !== 'users' || row.isAdmin === false) && !confirm && (
            <button
              type="button"
              className="setting-remove"
              disabled={busy}
              onClick={() => {
                setConfirm(true)
                setError('')
              }}
            >
              <Trash2 />
              Remove
            </button>
          )}
          <button type="button" disabled={busy} onClick={close}>
            Cancel
          </button>
          <button type="submit" className={confirm ? 'setting-remove' : 'primary'} disabled={busy}>
            {busy ? 'Working…' : confirm ? 'Confirm removal' : 'Save'}
          </button>
        </div>
      </form>
    </dialog>
  )
}

type FolderEntry = { name: string; path: string }
type Listing = {
  path: string
  parent: string | null
  directories: FolderEntry[]
  truncated: boolean
}

function FolderPicker({ request, initial }: { request: Api; initial: string }) {
  const [value, setValue] = useState(initial)
  const [path, setPath] = useState<string | null>(null)
  const [check, setCheck] = useState('')
  const listing = useQuery({
    queryKey: ['admin', 'browse', path],
    enabled: path !== null,
    staleTime: 0,
    queryFn: ({ signal }) =>
      request<Listing>(
        'filesystem/browse?path=' + encodeURIComponent(path ?? ''),
        undefined,
        signal
      ),
  })
  const quick = useQuery({
    queryKey: ['admin', 'quick-paths'],
    enabled: path !== null,
    staleTime: 0,
    queryFn: ({ signal }) =>
      request<{ paths: FolderEntry[] }>('filesystem/quick-paths', undefined, signal),
  })
  const status = useQuery({
    queryKey: ['admin', 'check', check],
    enabled: !!check,
    staleTime: 0,
    queryFn: ({ signal }) =>
      request<{ exists: boolean; isDirectory: boolean }>(
        'filesystem/check?path=' + encodeURIComponent(check),
        undefined,
        signal
      ),
  })
  const data = listing.data
  return (
    <div className="folder-picker">
      <label htmlFor="folder-path">Server path</label>
      <div>
        <input
          id="folder-path"
          required
          name="path"
          value={value}
          placeholder="/media/movies"
          onChange={(e) => {
            setCheck('')
            setValue(e.target.value)
          }}
          onBlur={() => setCheck(value)}
        />
        <button
          type="button"
          aria-expanded={path !== null}
          onClick={() => setPath(path === null ? value : null)}
        >
          <FolderOpen />
          {path === null ? 'Browse' : 'Close'}
        </button>
      </div>
      {path === null && (
        <small role="status">
          {!check
            ? 'Choose an existing folder inside the media root.'
            : status.isFetching
              ? 'Checking folder…'
              : (status.error?.message ??
                (status.data?.isDirectory
                  ? 'Folder available.'
                  : 'Folder unavailable or outside the media root.'))}
        </small>
      )}
      {path !== null && (
        <section aria-label="Select a server folder">
          <div>
            <button
              type="button"
              className="icon"
              aria-label="Parent folder"
              disabled={!data?.parent}
              onClick={() => setPath(data?.parent ?? '')}
            >
              <ArrowUp />
            </button>
            <select aria-label="Quick paths" value="" onChange={(e) => setPath(e.target.value)}>
              <option value="" disabled>
                Jump to…
              </option>
              {quick.data?.paths.map((item) => (
                <option key={item.path} value={item.path}>
                  {item.name}
                </option>
              ))}
            </select>
            <button
              type="button"
              className="primary"
              disabled={!data || listing.isFetching || listing.isError}
              onClick={() => {
                if (data) {
                  setValue(data.path)
                  setCheck(data.path)
                  setPath(null)
                }
              }}
            >
              Use folder
            </button>
          </div>
          {listing.isFetching ? (
            <small>Reading folder…</small>
          ) : listing.error ? (
            <div role="alert">
              {listing.error.message}
              {path && (
                <button type="button" onClick={() => setPath('')}>
                  Media root
                </button>
              )}
            </div>
          ) : (
            data && (
              <>
                <code>{data.path}</code>
                <div className="folder-list" key={path}>
                  {data.directories.map((item) => (
                    <button type="button" key={item.path} onClick={() => setPath(item.path)}>
                      <Folder />
                      {item.name}
                      <ChevronRight />
                    </button>
                  ))}
                  {!data.directories.length && <small>No visible subfolders</small>}
                  {data.truncated && (
                    <small>
                      Showing a partial list. Enter the full path to open another folder.
                    </small>
                  )}
                </div>
              </>
            )
          )}
        </section>
      )}
    </div>
  )
}

type NetworkPolicy = { options: { enabled: boolean; userId: string | null } }

function NetworkAccess({ users, request }: { users: Data[]; request: Api }) {
  const cache = useQueryClient()
  const key = ['admin', 'network-access']
  const policy = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => request<NetworkPolicy>('settings/network-access', undefined, signal),
    staleTime: 0,
  })
  const [choice, setChoice] = useState<string>()
  const save = useMutation({
    mutationFn: (id: string) =>
      request<NetworkPolicy>(
        'settings/network-access',
        { enabled: !!id, userId: id || null },
        undefined,
        'PUT'
      ),
    onSuccess: (result) => {
      cache.setQueryData(key, result)
      setChoice(undefined)
    },
  })
  if (policy.isError) return <p role="alert">Couldn’t load local access settings.</p>
  if (!policy.data) return null
  const { enabled, userId } = policy.data.options
  const saved = enabled ? userId ?? 'legacy' : ''
  const selected = choice ?? saved
  const account = users.find((user) => user.id === selected)
  return (
    <form
      className="setting-edit network-access"
      onSubmit={(event) => {
        event.preventDefault()
        if (selected !== saved && (!selected || account)) save.mutate(selected)
      }}
    >
      <div className="settings-title">
        <h2>Local network access</h2>
      </div>
      <p>
        Devices on your local network can open Hamster as the selected user without a password.
        If you use a reverse proxy, make sure it forwards the client IP.
      </p>
      <label>
        Local devices
        <select
          value={selected}
          disabled={save.isPending}
          onChange={(event) => {
            save.reset()
            setChoice(event.target.value)
          }}
        >
          <option value="">Require sign-in</option>
          {saved === 'legacy' && <option value="legacy" disabled>Oldest administrator (legacy)</option>}
          {selected && selected !== 'legacy' && !account && (
            <option value={selected} disabled>Account unavailable · Sign-in required</option>
          )}
          {users.map((user) => (
            <option value={user.id} key={user.id}>
              {user.email} · {user.isAdmin ? 'Administrator' : 'Member'}
            </option>
          ))}
        </select>
      </label>
      {(account?.isAdmin || selected === 'legacy') && (
        <p role="alert">Anyone on this network can manage the library. Choose a member to limit access.</p>
      )}
      <div className="setting-actions">
        {save.isError && <span role="alert">{save.error.message}</span>}
        {save.isSuccess && <span role="status">Local access saved.</span>}
        <button className="primary" disabled={save.isPending || selected === saved || (!!selected && !account)}>
          {save.isPending ? 'Saving…' : 'Save local access'}
        </button>
      </div>
    </form>
  )
}
