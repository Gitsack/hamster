import { useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Plus, Pencil, Trash2, X } from 'lucide-react'
import type { Api } from './api'
import type { ItemDetail, Section, User } from './types'
import './tags.css'

type Tag = { id: string; name: string; mediaCount: number }
type Entry = {
  id: string
  name: string
  context: string | null
  requested: boolean | null
  monitored: boolean | null
  qualityProfile: string | null
  tags: string[]
}
type Profile = { id: string; name: string; mediaType: string | null }
type Props = {
  request: Api
  writable: boolean
  user: User
  open: (section: Section, id: string) => void
}
const sections = {
  movies: 'Movies',
  tvshows: 'TV shows',
  artists: 'Artists',
  albums: 'Albums',
  authors: 'Authors',
  books: 'Books',
}
const media = {
  movies: 'movies',
  tvshows: 'tv',
  artists: 'music',
  albums: 'music',
  authors: 'books',
  books: 'books',
}
const actions = {
  assign: 'Add tag',
  unassign: 'Remove tag',
  request: 'Request',
  unrequest: 'Cancel request',
  monitor: 'Follow',
  unmonitor: 'Unfollow',
  updateQualityProfile: 'Set quality profile',
}
const kind = (section: Section) => section.slice(0, -1)
function useTags(request: Api, enabled = true) {
  return useQuery({
    queryKey: ['tags', 'all'],
    enabled,
    queryFn: ({ signal }) => request<Tag[]>('tags', undefined, signal),
  })
}
function useChange() {
  const cache = useQueryClient()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  async function run(work: () => Promise<string>) {
    setBusy(true)
    setError('')
    setNotice('')
    try {
      const msg = await work()
      await cache.invalidateQueries({ queryKey: ['tags'] })
      setNotice(msg)
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not save changes')
    } finally {
      setBusy(false)
    }
  }
  return { busy, run, error, notice }
}

export function ItemTags({
  request,
  writable,
  item,
  section,
}: {
  request: Api
  writable: boolean
  item: ItemDetail
  section: Section
}) {
  const all = useTags(request, writable)
  const mediaType = kind(section)
  const current = useQuery({
    queryKey: ['tags', mediaType, item.id],
    queryFn: ({ signal }) =>
      request<Tag[]>(
        'tags/media?mediaType=' + mediaType + '&mediaId=' + item.id,
        undefined,
        signal
      ),
  })
  const { run, error, busy } = useChange()
  const available = all.data?.filter((tag) => !current.data?.some((row) => row.id === tag.id)) ?? []
  function change(id: string, operation: string) {
    void run(async () => {
      await request('tags/' + id + '/' + operation, { mediaType, mediaId: item.id })
      return ''
    })
  }
  if (current.isError) return <p role="alert">{current.error.message}</p>
  if (!current.data || (!current.data.length && !available.length)) return null
  return (
    <div className="item-tags" aria-label="Tags">
      {current.data.map((tag) =>
        writable ? (
          <button
            key={tag.id}
            aria-label={'Remove ' + tag.name}
            disabled={busy}
            onClick={() => change(tag.id, 'unassign')}
          >
            {tag.name}
            <X />
          </button>
        ) : (
          <span key={tag.id}>{tag.name}</span>
        )
      )}
      {writable && available.length > 0 && (
        <select
          aria-label="Add tag"
          value=""
          disabled={busy}
          onChange={(e) => change(e.target.value, 'assign')}
        >
          <option value="" disabled>
            + Tag
          </option>
          {available.map((tag) => (
            <option key={tag.id} value={tag.id}>
              {tag.name}
            </option>
          ))}
        </select>
      )}
      {error && <p role="alert">{error}</p>}
    </div>
  )
}

export default function Tags({ request, writable, user, open }: Props) {
  const editable = writable && user.isAdmin
  const all = useTags(request)
  const tags = all.data ?? []
  const [editing, setEditing] = useState<Tag | null | undefined>()
  const [section, setSection] = useState<Section>('movies')
  const [filter, setFilter] = useState('')
  const [search, setSearch] = useState('')
  const [offset, setOffset] = useState(0)
  const [selected, setSelected] = useState<string[]>([])
  const [action, setAction] = useState<keyof typeof actions>('assign')
  const [choice, setChoice] = useState('')
  const { run, busy, error, notice } = useChange()
  const mediaType = kind(section)
  const query = useQuery({
    queryKey: ['tags', 'catalog', section, filter, offset, search],
    queryFn: ({ signal }) => {
      const params = new URLSearchParams({ mediaType, search, offset: String(offset) })
      if (filter) params.set('tagId', filter)
      return request<{ items: Entry[]; more: boolean }>('tags/catalog?' + params, undefined, signal)
    },
  })
  const rows = query.data?.items ?? []
  const creator = section === 'artists' || section === 'authors'
  const child = section === 'books' || section === 'albums'
  const assigning = action === 'assign' || action === 'unassign'
  const profile = action === 'updateQualityProfile'
  const profiles = useQuery({
    queryKey: ['admin', 'qualityprofiles'],
    enabled: editable && profile,
    queryFn: ({ signal }) => request<Profile[]>('qualityprofiles', undefined, signal),
  })
  function reset(page = 0) {
    setOffset(page)
    setSelected([])
  }
  function edit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const name = String(new FormData(e.currentTarget).get('name')).trim()
    void run(async () => {
      await request(
        editing ? 'tags/' + editing.id : 'tags',
        { name },
        undefined,
        editing ? 'PUT' : 'POST'
      )
      setEditing(undefined)
      return 'Tag saved.'
    })
  }
  function remove(tag: Tag) {
    if (
      window.confirm(
        'Remove “' +
          tag.name +
          '” from all ' +
          tag.mediaCount +
          ' linked items and delete the tag? Media files are kept.'
      )
    ) {
      void run(async () => {
        await request('tags/' + tag.id, undefined, undefined, 'DELETE')
        if (filter === tag.id) {
          setFilter('')
          reset()
        }
        setChoice('')
        setEditing(undefined)
        return 'Tag removed.'
      })
    }
  }
  function apply() {
    if (!selected.length) return
    void run(async () => {
      if (assigning) {
        const data = await request<{ assigned?: number; removed?: number; skipped: number }>(
          'tags/' + choice + '/bulk-' + action,
          { mediaType, mediaIds: selected }
        )
        setSelected([])
        setOffset(0)
        return (data.assigned ?? data.removed) + ' changed · ' + data.skipped + ' unchanged'
      }
      const data = await request<{ processed: number }>(section + '/bulk', {
        ids: selected,
        action,
        qualityProfileId: profile ? choice : undefined,
      })
      setSelected([])
      return data.processed + ' updated'
    })
  }
  return (
    <div className="tag-browser">
      <div className="tag-heading">
        <h1>Tags</h1>
        {editable && (
          <button onClick={() => setEditing(null)}>
            <Plus />
            New tag
          </button>
        )}
      </div>
      {editable && editing !== undefined && (
        <form key={editing?.id ?? 'new'} onSubmit={edit}>
          <input
            aria-label="Tag name"
            name="name"
            placeholder="Tag name"
            autoFocus
            defaultValue={editing?.name}
            required
            maxLength={255}
          />
          <button className="primary" disabled={busy}>
            Save tag
          </button>
          <button type="button" onClick={() => setEditing(undefined)}>
            Cancel
          </button>
          {editing && (
            <button disabled={busy} type="button" onClick={() => remove(editing)}>
              <Trash2 />
              Delete
            </button>
          )}
        </form>
      )}
      {all.isError && <p role="alert">{all.error.message}</p>}
      <div className="tag-filter">
        <button
          aria-pressed={!filter}
          onClick={() => {
            setFilter('')
            reset()
          }}
        >
          All
        </button>
        {tags.map((tag) => (
          <span key={tag.id}>
            <button
              aria-pressed={filter === tag.id}
              onClick={() => {
                setFilter(tag.id)
                reset()
              }}
            >
              {tag.name} <small>{tag.mediaCount}</small>
            </button>
            {editable && filter === tag.id && (
              <button aria-label={'Edit ' + tag.name} onClick={() => setEditing(tag)}>
                <Pencil />
              </button>
            )}
          </span>
        ))}
      </div>
      <div className="tag-controls">
        <select
          aria-label="Library"
          value={section}
          onChange={(e) => {
            setSection(e.target.value as Section)
            setSearch('')
            reset()
            setAction('assign')
            setChoice('')
          }}
        >
          {Object.entries(sections).map(([v, n]) => (
            <option key={v} value={v}>
              {n}
            </option>
          ))}
        </select>
        <input
          aria-label="Search titles"
          placeholder={'Search ' + sections[section].toLowerCase()}
          type="search"
          value={search}
          onChange={(e) => {
            setSearch(e.target.value)
            reset()
          }}
        />
      </div>
      {editable && rows.length > 0 && (
        <div className="tag-controls tag-batch">
          <label>
            <input
              type="checkbox"
              checked={selected.length === rows.length}
              onChange={(e) => setSelected(e.target.checked ? rows.map((r) => r.id) : [])}
            />
            {selected.length ? selected.length + ' selected' : 'Select page'}
          </label>
          {selected.length > 0 && (
            <>
              <select
                aria-label="Bulk action"
                value={action}
                onChange={(e) => {
                  setAction(e.target.value as keyof typeof actions)
                  setChoice('')
                }}
              >
                {Object.entries(actions)
                  .filter(
                    ([a]) =>
                      !(
                        (creator && ['request', 'unrequest'].includes(a)) ||
                        (child && ['monitor', 'unmonitor', 'updateQualityProfile'].includes(a))
                      )
                  )
                  .map(([k, v]) => (
                    <option key={k} value={k}>
                      {v}
                    </option>
                  ))}
              </select>
              {(assigning || profile) && (
                <select
                  aria-label={profile ? 'Quality profile' : 'Tag'}
                  value={choice}
                  onChange={(e) => setChoice(e.target.value)}
                >
                  <option value="">{profile ? 'Choose profile' : 'Choose tag'}</option>
                  {(profile
                    ? (profiles.data ?? []).filter(
                        (p) => !p.mediaType || p.mediaType === media[section]
                      )
                    : tags
                  ).map((t) => (
                    <option key={t.id} value={t.id}>
                      {t.name}
                    </option>
                  ))}
                </select>
              )}
              <button
                className="primary"
                disabled={busy || ((assigning || profile) && !choice)}
                onClick={apply}
              >
                Apply
              </button>
            </>
          )}
        </div>
      )}
      {error && <p role="alert">{error}</p>}
      {profile && profiles.isError && <p role="alert">{profiles.error.message}</p>}
      {notice && <p role="status">{notice}</p>}
      {query.isPending ? (
        <p>Loading library…</p>
      ) : query.isError ? (
        <p role="alert">{query.error.message}</p>
      ) : !rows.length ? (
        <p>No matches in {sections[section].toLowerCase()}.</p>
      ) : (
        rows.map((row) => (
          <div key={row.id} className="tag-entry">
            {editable && (
              <input
                type="checkbox"
                aria-label={'Select ' + row.name}
                checked={selected.includes(row.id)}
                onChange={(e) =>
                  setSelected(
                    e.target.checked
                      ? [...selected, row.id]
                      : selected.filter((id) => id !== row.id)
                  )
                }
              />
            )}
            <button onClick={() => open(section, row.id)}>
              {row.name}
              <small>
                {[
                  row.context,
                  row.qualityProfile,
                  row.monitored ? 'Following' : '',
                  row.requested ? 'Requested' : '',
                ]
                  .filter(Boolean)
                  .join(' · ')}
              </small>
            </button>
            <div>
              {row.tags.map((t) => (
                <span key={t}>{t}</span>
              ))}
            </div>
          </div>
        ))
      )}
      {(offset > 0 || query.data?.more) && (
        <div className="tag-controls">
          <button disabled={!offset} onClick={() => reset(offset - 50)}>
            Previous
          </button>
          <span>Page {offset / 50 + 1}</span>
          <button disabled={!query.data?.more} onClick={() => reset(offset + 50)}>
            Next
          </button>
        </div>
      )}
    </div>
  )
}
