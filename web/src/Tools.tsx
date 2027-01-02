import { useActivityCounts } from './DownloadSummary'
import { fileSize } from './FileRow'
import { useQueryClient } from '@tanstack/react-query'
import { lazy, Suspense, useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { ReleaseDialog } from './ReleaseDialog'
import { ClearPlace, PlayAll } from './Player'
import { reportsPath } from './ReportProblem'
import { TvRemoval } from './TvRemoval'
import {
  Search as Lens,
  Bell,
  LibraryBig,
  Ellipsis,
  Files,
  ChevronDown,
  Trash2,
  Pencil,
} from 'lucide-react'
import type { Route } from './navigation'
export type { Page } from './navigation'
import type { Api } from './api'
import type { User, ItemDetail, Section } from './types'
import { releaseQuery } from './kinds'
import './tools.css'
import { NotFound } from './NotFound'
import { SettingsOverview, SettingsTabs, DiscoverySettings, settingsArea } from './Settings'

const Missing = lazy(() => import('./Missing'))
const Watchlist = lazy(() => import('./Watchlist'))
const SaveItem = lazy(() => import('./Watchlist').then((m) => ({ default: m.SaveItem })))
const Integrations = lazy(() => import('./Integrations'))
const Lists = lazy(() => import('./Lists'))
export const EditionActions = lazy(() => import('./EditionActions'))
const PlaybackSettings = lazy(() => import('./PlaybackSettings'))
const Naming = lazy(() => import('./Naming'))
const RenameItem = lazy(() => import('./Naming').then((m) => ({ default: m.RenameItem })))
const MediaFiles = lazy(() => import('./MediaFiles'))
const Connections = lazy(() => import('./Connections'))
const Enrich = lazy(() => import('./Enrich'))
const Versions = lazy(() => import('./Versions'))
const Copies = lazy(() => import('./Versions').then((m) => ({ default: m.Copies })))
const Review = lazy(() => import('./Review'))
const Formats = lazy(() => import('./Formats'))
const Tags = lazy(() => import('./Tags'))
export const ItemTags = lazy(() => import('./Tags').then((m) => ({ default: m.ItemTags })))
const Recommendations = lazy(() => import('./Recommendations'))
const Home = lazy(() => import('./Home'))
const Calendar = lazy(() => import('./Calendar'))
const Storage = lazy(() => import('./Storage'))
const Automation = lazy(() => import('./Automation'))
const System = lazy(() => import('./System'))
const Prowlarr = lazy(() => import('./Prowlarr'))
const Account = lazy(() => import('./Account'))
const Discover = lazy(() => import('./Discover'))
const LibrarySearch = lazy(() => import('./LibrarySearch'))
const ImportNavigation = lazy(() =>
  import('./Activity').then((m) => ({ default: m.ImportNavigation }))
)
const Activity = lazy(() => import('./Activity'))
const Reports = lazy(() => import('./Reports'))
const Admin = lazy(() => import('./Admin'))
const Search = lazy(() => import('./Search'))
const Imports = lazy(() => import('./Imports'))
const EditItem = lazy(() => import('./EditItem'))
export type Context = {
  request: Api
  writable: boolean
  /** False until the server has said whether it is writable. */
  ready: boolean
  user: User
  jobs: boolean
  enabled: Section[]
  refresh: () => void
}

function ClientSettings({ context }: { context: Context }) {
  const { request, user, writable } = context
  const counts = useActivityCounts(request, user)
  const unreachable = counts.isError ? undefined : counts.data?.unreachable
  return (
    <>
      {!!unreachable?.length && (
        <p className="connection-warning" role="status">
          Unreachable at last sync · {unreachable.map((client) => client.name).join(', ')}
        </p>
      )}
      <Admin request={request} writable={writable} sections={['downloadclients']} />
    </>
  )
}

export function ToolPage({ context, page }: { context: Context; page: Route }) {
  const { request, writable, user } = context
  const params = new URLSearchParams(location.hash.split('?')[1])
  const discoverKey =
    params.has('q') || ['person', 'collection', 'similar'].includes(params.get('lane') ?? '')
      ? location.hash
      : ''
  const open = (section: Section, id: string) => {
    location.hash = '/' + section + '/' + id
  }
  return (
    <div className="workspace">
      <div className="ws-body" data-settings={!!settingsArea(page)} key={page}>
        {user.isAdmin && <SettingsTabs page={page} />}
        <Suspense fallback={<p role="status">Loading…</p>}>
          {user.isAdmin && (page === 'Imports' || page === 'Review') && (
            <ImportNavigation user={user} request={request} />
          )}
          {page === 'Missing' && <Missing context={context} />}
          {page === 'Overview' && <Home context={context} />}
          {(page === 'Watchlist' || page === 'Requests') && (
            <Watchlist
              request={request}
              writable={writable}
              user={user}
              open={open}
              mine={page === 'Requests'}
            />
          )}
          {page === 'Calendar' && <Calendar request={request} user={user} open={open} />}
          {page === 'For you' && (
            <Recommendations request={request} writable={writable} user={user} />
          )}
          {page === 'Naming' && user.isAdmin && <Naming request={request} writable={writable} />}
          {page === 'Connections' && user.isAdmin && (
            <Connections request={request} writable={writable} />
          )}
          {page === 'Playback' && user.isAdmin && (
            <PlaybackSettings request={request} writable={writable} />
          )}
          {page === 'Storage' && user.isAdmin && <Storage context={context} />}
          {page === 'Automation' && user.isAdmin && <Automation context={context} />}
          {page === 'System' && user.isAdmin && (
            <System user={user} request={request} writable={writable} />
          )}
          {page === 'Prowlarr' && user.isAdmin && (
            <Prowlarr request={request} writable={writable} />
          )}
          {page === 'Activity' &&
            (location.hash.startsWith(reportsPath) ? (
              <Reports context={context} />
            ) : (
              <Activity request={request} writable={writable} user={user} />
            ))}
          {page === 'Account' && <Account request={request} writable={writable} user={user} />}
          {page === 'Discover' && user.isAdmin && (
            <Discover
              key={discoverKey}
              userId={user.id}
              admin={user.isAdmin}
              enabled={context.enabled}
              request={request}
              writable={writable}
              refresh={context.refresh}
            />
          )}
          {page === 'Discover' && !user.isAdmin && (
            // Lookups live in the address, so Back returns to the results. Filmographies start over.
            <LibrarySearch key={params.has('lane') ? discoverKey : ''} context={context} />
          )}
          {page === 'Releases' && user.isAdmin && (
            <Search request={request} writable={writable} initialQuery="" />
          )}
          {page === 'Imports' && user.isAdmin && <Imports request={request} writable={writable} />}
          {page === 'Integrations' && user.isAdmin && (
            <Integrations request={request} writable={writable} />
          )}
          {page === 'Review' && user.isAdmin && <Review request={request} writable={writable} />}
          {page === 'Lists' && user.isAdmin && <Lists request={request} writable={writable} />}
          {page === 'Versions' && user.isAdmin && (
            <Versions request={request} writable={writable} />
          )}
          {page === 'Formats' && user.isAdmin && <Formats request={request} writable={writable} />}
          {page === 'Tags' && user.isAdmin && (
            <Tags request={request} writable={writable} user={user} open={open} />
          )}
          {page === 'Not found' && <NotFound />}
          {user.isAdmin && (
            <>
              {page === 'Settings' && <SettingsOverview context={context} />}
              {page === 'Discovery' && <DiscoverySettings context={context} />}
              {page === 'Media' && (
                <Admin
                  request={request}
                  writable={writable}
                  sections={['settings', 'rootfolders']}
                />
              )}
              {page === 'Quality' && (
                <Admin request={request} writable={writable} sections={['qualityprofiles']} />
              )}
              {page === 'Users' && (
                <>
                  {user.localAccess && (
                    <p>Sign in with a password from the sidebar to manage users and local access.</p>
                  )}
                  <Admin request={request} writable={writable && !user.localAccess} sections={['users']} />
                </>
              )}
              {page === 'Indexers' && (
                <Admin request={request} writable={writable} sections={['indexers']} />
              )}
              {page === 'Download clients' && <ClientSettings context={context} />}
            </>
          )}
        </Suspense>
      </div>
    </div>
  )
}

type ItemProps = { context: Context; item: ItemDetail; section: Section }

export function ItemFiles({ context, item, section }: ItemProps) {
  const { request, writable, refresh, user } = context
  // A link such as #/movies/{id}?files opens the title at its files.
  const [linked] = useState(() => location.hash.endsWith('?files'))
  const [open, setOpen] = useState(linked)
  const panel = useRef<HTMLDetailsElement>(null)
  useEffect(() => {
    if (linked) panel.current?.scrollIntoView()
  }, [linked])
  const file = item.movieFile ?? item.file
  const creator = section === 'artists' || section === 'authors'
  const rename =
    user.isAdmin &&
    writable &&
    (creator || section === 'movies' || section === 'tvshows') &&
    (item.hasFile || file || item.rows?.some((row) => row.available || row.media))
  if (creator ? !rename : !user.isAdmin && !file) return null
  const size = fileSize(file?.size)
  return (
    <details
      ref={panel}
      open={open}
      className="file-section"
      onToggle={(e) => setOpen(e.currentTarget.open)}
    >
      <summary>
        <Files />
        Files
        {size && <span>{size}</span>}
        <ChevronDown />
      </summary>
      {open && (
        <div className="file-content">
          <Suspense fallback={<p role="status">Loading files…</p>}>
            {rename && (
              <div className="file-rename">
                <RenameItem
                  request={request}
                  writable={writable}
                  item={item}
                  section={section}
                  refresh={refresh}
                />
              </div>
            )}
            {!creator && (
              <MediaFiles
                request={request}
                admin={user.isAdmin}
                writable={writable}
                item={item}
                section={section}
                refresh={refresh}
              />
            )}
            {user.isAdmin && (section === 'movies' || section === 'tvshows') && (
              <Copies
                movieId={item.id}
                title={item.title}
                request={request}
                writable={writable}
                tv={section === 'tvshows'}
              />
            )}
          </Suspense>
        </div>
      )}
    </details>
  )
}

function ItemTools({ context, item, section, releases }: ItemProps & { releases?: ReactNode }) {
  const { request, writable, refresh, user } = context
  const manage = user.isAdmin && writable
  const creator = section === 'authors' || section === 'artists'
  const video = section === 'movies' || section === 'tvshows'
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const cache = useQueryClient()
  const [reviewShow, setReviewShow] = useState(false)
  const [editing, setEditing] = useState(false)
  const removable =
    !item.hasFile && !item.rows?.length && !(creator ? item.monitored : item.requested)
  async function remove() {
    if (
      busy ||
      !window.confirm(
        'Remove “' +
          item.title +
          '” from the shared library for everyone? This cannot be undone. Files on disk are kept.'
      )
    )
      return
    const path = section + '/' + item.id
    setBusy(true)
    setError('')
    try {
      await request(path, { confirm: true }, undefined, 'DELETE')
      cache.removeQueries({ queryKey: ['metadata', path] })
      void cache.invalidateQueries({ queryKey: ['imports'] })
      location.hash = '/' + section
      refresh()
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  async function change(field: 'monitored' | 'requested') {
    setBusy(true)
    setError('')
    try {
      await request(section + '/' + item.id, { [field]: !item[field] }, undefined, 'PUT')
      refresh()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Update failed.')
    } finally {
      setBusy(false)
    }
  }
  const props = { request, writable, item, section, refresh }
  const menuId = useId()
  const trigger = useRef<HTMLButtonElement>(null)
  const menu = useRef<HTMLDivElement>(null)
  const [loaded, setLoaded] = useState(false)
  const [notice, setNotice] = useState('')
  return (
    <>
      <span className="sr" role="status">
        {notice}
      </span>
      <button
        className="detail-icon more-actions"
        aria-label="More actions"
        title="More actions"
        ref={trigger}
        popoverTarget={menuId}
      >
        <Ellipsis />
      </button>
      <div
        className="item-tools"
        ref={menu}
        id={menuId}
        popover="auto"
        role="group"
        aria-label="More actions"
        onBeforeToggle={(e) => {
          if (e.newState !== 'open') return
          setLoaded(true)
          setNotice('')
          const rect = trigger.current!.getBoundingClientRect()
          const above = rect.bottom > innerHeight - 310 && rect.top > innerHeight - rect.bottom
          const menu = e.currentTarget.style
          // The menu is up to 252px wide, which a button on the left leaves no room for.
          menu.right = Math.max(12, Math.min(innerWidth - rect.right, innerWidth - 264)) + 'px'
          menu.top = above ? 'auto' : rect.bottom + 6 + 'px'
          menu.bottom = above ? innerHeight - rect.top + 6 + 'px' : 'auto'
          menu.maxHeight = Math.max(80, (above ? rect.top : innerHeight - rect.bottom) - 18) + 'px'
        }}
        onClick={(e) => {
          if ((e.target as Element).closest('button[aria-haspopup="dialog"]'))
            e.currentTarget.hidePopover()
        }}
      >
        {section === 'tvshows' && <PlayAll item={item} />}
        {releases}
        {loaded && writable && !creator && (
          <Suspense fallback={<p role="status">Loading watchlist…</p>}>
            <SaveItem
              request={request}
              writable={writable}
              user={user}
              item={item}
              section={section}
            />
          </Suspense>
        )}
        {writable && section === 'books' && item.readerFile && (
          <ClearPlace
            context={context}
            file={item.readerFile}
            title={item.title}
            cleared={() => {
              menu.current?.hidePopover()
              trigger.current?.focus()
              setNotice('Reading position cleared')
            }}
          />
        )}
        {manage && (
          <button aria-haspopup="dialog" onClick={() => setEditing(true)}>
            <Pencil />
            Edit
          </button>
        )}
        {manage && (creator || video) && (
          <button disabled={busy} aria-pressed={item.monitored} onClick={() => change('monitored')}>
            <Bell />
            {item.monitored ? 'Unfollow' : 'Follow'}
          </button>
        )}
        {/* Nothing left to request once every file is on disk. */}
        {manage && !creator && (item.requested || item.partial || !item.hasFile) && (
          <button disabled={busy} aria-pressed={item.requested} onClick={() => change('requested')}>
            <LibraryBig />
            {item.requested ? 'Clear library request' : 'Request for library'}
          </button>
        )}

        {error && <p role="alert">{error}</p>}
        {loaded && manage && (
          <Suspense fallback={<p role="status">Loading actions…</p>}>
            {/* Open Library and TMDB only know authors, ebooks and films. */}
            {(!item.kind || ['movie', 'ebook', 'author'].includes(item.kind)) && (
              <Enrich {...props} />
            )}
            {section === 'books' && item.kind === 'ebook' && (
              <EditionActions request={request} item={item} section={section} refresh={refresh} />
            )}
            {(section === 'tvshows' || removable) && (
              <button
                className="remove-entry"
                disabled={busy}
                aria-haspopup={section === 'tvshows' ? 'dialog' : undefined}
                onClick={() => (section === 'tvshows' ? setReviewShow(true) : void remove())}
              >
                <Trash2 /> Remove from library
              </button>
            )}
          </Suspense>
        )}
      </div>
      {editing && manage && (
        <Suspense fallback={null}>
          <EditItem
            request={request}
            item={item}
            section={section}
            refresh={refresh}
            close={() => setEditing(false)}
          />
        </Suspense>
      )}
      {reviewShow && manage && section === 'tvshows' && (
        <TvRemoval
          request={request}
          showId={item.id}
          close={() => setReviewShow(false)}
          removed={() => {
            setReviewShow(false)
            cache.removeQueries({ queryKey: ['metadata', 'tvshows/' + item.id] })
            location.hash = '/tvshows'
            refresh()
          }}
        />
      )}
    </>
  )
}

export function Tools({ context, item, section }: ItemProps) {
  const { request, writable, user } = context
  const creator = section === 'authors' || section === 'artists'
  const [open, setOpen] = useState(false)
  const playAll = section === 'tvshows' && item.rows?.some((row) => row.media)
  if (!user.isAdmin && (!writable || creator) && !playAll) return null
  const playable = item.media || item.downloadUrl || item.rows?.some((row) => row.media)
  const findReleases = user.isAdmin && (
    <button
      className="find-releases"
      title="Find releases"
      aria-label="Find releases"
      aria-haspopup="dialog"
      onClick={() => setOpen(true)}
    >
      <Lens />
      <span>Find releases</span>
    </button>
  )
  return (
    <div className="item-actions" role="group" aria-label="Library actions">
      {!playable && findReleases}
      {(writable || playable) && (
        <ItemTools
          context={context}
          item={item}
          section={section}
          releases={playable ? findReleases : undefined}
        />
      )}
      {user.isAdmin && open && (
        <ReleaseDialog
          request={request}
          writable={writable}
          initialQuery={releaseQuery(item)}
          image={item.posterUrl}
          hasFile={item.hasFile}
          target={{ section, id: item.id }}
          close={() => {
            setOpen(false)
            context.refresh()
          }}
        />
      )}
    </div>
  )
}
