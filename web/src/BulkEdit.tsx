import { useId, useRef, useState, type ReactNode } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Award, Bell, BellOff, BookmarkMinus, BookmarkPlus, Search, Tag, X } from 'lucide-react'
import type { LibraryItem, Section } from './types'
import type { Context } from './Tools'
import { BulkSearch } from './BulkSearch'
import { inBatches } from './selection'
import './bulk-edit.css'

const nouns: Record<Section, [string, string]> = {
  movies: ['movie', 'movies'],
  tvshows: ['TV show', 'TV shows'],
  albums: ['album', 'albums'],
  artists: ['artist', 'artists'],
  books: ['book', 'books'],
  authors: ['author', 'authors'],
}
const profileMedia: Partial<Record<Section, string>> = {
  movies: 'movies',
  tvshows: 'tv',
  artists: 'music',
  authors: 'books',
}

/** Titles a search can fill. Files on disk and unreleased films have nothing to find. */
function searchable(section: Section, items: LibraryItem[]) {
  if (section === 'artists' || section === 'authors') return []
  if (section === 'tvshows') return items.filter((item) => !item.hasFile || item.partial)
  return items.filter((item) => !item.hasFile && !item.partial && !item.upcoming)
}

/** Why a selection leaves nothing to search. */
function nothingToFind(items: LibraryItem[]) {
  const upcoming = items.filter((item) => item.upcoming).length
  return (
    'Nothing to find: ' +
    (upcoming === items.length
      ? 'not released yet'
      : upcoming
        ? 'files already there or not released yet'
        : 'files already there')
  )
}

function Menu({
  label,
  icon,
  disabled,
  children,
}: {
  label: string
  icon: ReactNode
  disabled: boolean
  children: ReactNode
}) {
  const id = useId()
  const trigger = useRef<HTMLButtonElement>(null)
  const [loaded, setLoaded] = useState(false)
  return (
    <>
      <button ref={trigger} popoverTarget={id} disabled={disabled}>
        {icon}
        {label}
      </button>
      <div
        id={id}
        popover="auto"
        role="group"
        aria-label={label}
        className="item-tools bulk-menu"
        onBeforeToggle={(event) => {
          if (event.newState !== 'open') return
          setLoaded(true)
          const rect = trigger.current!.getBoundingClientRect()
          const above = rect.top > innerHeight - rect.bottom
          const menu = event.currentTarget.style
          menu.left = Math.max(16, Math.min(rect.left, innerWidth - 268)) + 'px'
          menu.top = above ? 'auto' : rect.bottom + 6 + 'px'
          menu.bottom = above ? innerHeight - rect.top + 6 + 'px' : 'auto'
          menu.maxHeight = (above ? rect.top : innerHeight - rect.bottom) - 18 + 'px'
        }}
        onClick={(event) => {
          if ((event.target as Element).closest('button')) event.currentTarget.hidePopover()
        }}
      >
        {loaded && children}
      </div>
    </>
  )
}

type Option = { id: string; name: string; mediaType?: string | null }

function Profiles({
  context,
  section,
  choose,
}: {
  context: Context
  section: Section
  choose: (profile: Option) => void
}) {
  const { data, error } = useQuery({
    queryKey: ['admin', 'qualityprofiles'],
    queryFn: ({ signal }) => context.request<Option[]>('qualityprofiles', undefined, signal),
  })
  const profiles = data?.filter((p) => !p.mediaType || p.mediaType === profileMedia[section])
  if (error) return <p role="alert">{error.message}</p>
  if (!profiles) return <p role="status">Loading profiles…</p>
  if (!profiles.length)
    return (
      <p>
        No profile for this library. <a href="#/tools/quality">Add one</a>
      </p>
    )
  return profiles.map((profile) => (
    <button key={profile.id} onClick={() => choose(profile)}>
      {profile.name}
    </button>
  ))
}

function TagChoices({
  context,
  choose,
}: {
  context: Context
  choose: (tag: Option, add: boolean) => void
}) {
  const { data, error } = useQuery({
    queryKey: ['tags', 'all'],
    queryFn: ({ signal }) => context.request<Option[]>('tags', undefined, signal),
  })
  if (error) return <p role="alert">{error.message}</p>
  if (!data) return <p role="status">Loading tags…</p>
  if (!data.length)
    return (
      <p>
        No tags yet. <a href="#/tools/tags">Create one</a>
      </p>
    )
  return data.map((tag) => (
    <div key={tag.id} className="bulk-tag">
      <span>{tag.name}</span>
      <button aria-label={'Add tag ' + tag.name} onClick={() => choose(tag, true)}>
        Add
      </button>
      <button aria-label={'Remove tag ' + tag.name} onClick={() => choose(tag, false)}>
        Remove
      </button>
    </div>
  ))
}

/** Actions for the selected titles. Render only for administrators with write access. */
export function BulkBar({
  context,
  section,
  selected,
  total,
  selectAll,
  clear,
  done,
}: {
  context: Context
  section: Section
  selected: LibraryItem[]
  total: number
  selectAll: () => void
  clear: () => void
  done: () => void
}) {
  const { request, refresh } = context
  const cache = useQueryClient()
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const [error, setError] = useState('')
  const [searching, setSearching] = useState<LibraryItem[]>()
  const child = section === 'albums' || section === 'books'
  const missing = searchable(section, selected)
  const searches = section !== 'artists' && section !== 'authors'
  const reason = searches && selected.length && !missing.length ? nothingToFind(selected) : ''
  const reasonId = useId()
  const idle = busy || !selected.length
  const count = (n: number) => n.toLocaleString() + ' ' + nouns[section][n === 1 ? 0 : 1]

  async function run(send: (ids: string[]) => Promise<number>, done: (changed: number) => string) {
    setBusy(true)
    setNotice('')
    setError('')
    let changed = 0
    try {
      for (const ids of inBatches(selected.map((item) => item.id))) changed += await send(ids)
      setNotice(done(changed))
    } catch (e) {
      const message = e instanceof Error ? e.message : 'Update failed.'
      setError(changed ? count(changed) + ' changed, then: ' + message : message)
    } finally {
      setBusy(false)
      refresh()
    }
  }
  const edit = (action: string, done: (text: string) => string, qualityProfileId?: string) =>
    run(
      async (ids) =>
        (await request<{ processed: number }>(section + '/bulk', { ids, action, qualityProfileId }))
          .processed,
      (changed) => done(count(changed))
    )
  const tag = ({ id, name }: Option, add: boolean) =>
    run(
      async (mediaIds) => {
        const data = await request<{ assigned?: number; removed?: number }>(
          'tags/' + id + (add ? '/bulk-assign' : '/bulk-unassign'),
          { mediaType: section.slice(0, -1), mediaIds }
        )
        await cache.invalidateQueries({ queryKey: ['tags'] })
        return data.assigned ?? data.removed ?? 0
      },
      (changed) =>
        changed
          ? (add ? 'Added “' : 'Removed “') + name + (add ? '” to ' : '” from ') + count(changed)
          : (add ? 'Already tagged “' : 'None tagged “') + name + '”'
    )

  return (
    <div className="bulk-bar" role="group" aria-label="Bulk actions">
      <div className="bulk-count">
        <strong role="status">{selected.length.toLocaleString()} selected</strong>
        {selected.length < total ? (
          <button onClick={selectAll}>Select all {total.toLocaleString()}</button>
        ) : (
          <button disabled={!total} onClick={clear}>
            Clear selection
          </button>
        )}
      </div>
      <div className="bulk-actions">
        {child ? (
          <>
            <button disabled={idle} onClick={() => edit('request', (text) => 'Requested ' + text)}>
              <BookmarkPlus />
              Request
            </button>
            <button
              disabled={idle}
              onClick={() => {
                // The book list holds requested books and files, so these leave the page.
                const leaving = section === 'books' ? missing.length : 0
                if (
                  leaving &&
                  !window.confirm(
                    'Clear ' +
                      (selected.length === 1 ? 'this request' : 'these requests') +
                      '? ' +
                      count(leaving) +
                      ' without a file will leave this list. You can request them again from the author.'
                  )
                )
                  return
                void edit('unrequest', (text) => 'Cleared the request for ' + text)
              }}
            >
              <BookmarkMinus />
              Clear request
            </button>
          </>
        ) : (
          <>
            <button disabled={idle} onClick={() => edit('monitor', (text) => 'Following ' + text)}>
              <Bell />
              Follow
            </button>
            <button
              disabled={idle}
              onClick={() => edit('unmonitor', (text) => 'Unfollowed ' + text)}
            >
              <BellOff />
              Unfollow
            </button>
            <Menu label="Quality profile" icon={<Award />} disabled={idle}>
              <Profiles
                context={context}
                section={section}
                choose={({ id, name }) =>
                  void edit('updateQualityProfile', (text) => 'Set “' + name + '” for ' + text, id)
                }
              />
            </Menu>
          </>
        )}
        <Menu label="Tags" icon={<Tag />} disabled={idle}>
          <TagChoices context={context} choose={(choice, add) => void tag(choice, add)} />
        </Menu>
        {searches && (
          <button
            disabled={busy || !missing.length}
            aria-haspopup="dialog"
            aria-describedby={reason ? reasonId : undefined}
            onClick={() => {
              setNotice('')
              setError('')
              setSearching(missing)
            }}
          >
            <Search />
            Find matches
            {missing.length > 0 && <small>{missing.length.toLocaleString()}</small>}
          </button>
        )}
      </div>
      {/* Visible, because a disabled button shows no tooltip on touch. It stays mounted so
          screen readers announce it when it changes. */}
      {searches && (
        <p id={reasonId} className="bulk-reason" role="status">
          {reason}
        </p>
      )}
      {notice && <p role="status">{notice}</p>}
      {error && <p role="alert">{error}</p>}
      <button
        className="icon bulk-done"
        aria-label="Done selecting"
        title="Done (Esc)"
        onClick={done}
      >
        <X />
      </button>
      {searching && (
        <BulkSearch
          context={context}
          section={section}
          items={searching}
          close={() => setSearching(undefined)}
        />
      )}
    </div>
  )
}
