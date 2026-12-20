import { lazy, Suspense, useId, useState, useLayoutEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import {
  CircleDashed,
  ChevronDown,
  Music2,
  Link2,
  MonitorPlay,
  FilePenLine,
  ListPlus,
  Copy,
  Sliders,
  BookMarked,
  Tags as TagIcon,
  Cable,
  ListFilter,
  Heart,
  LayoutGrid,
  CalendarDays,
  Compass,
  HardDrive,
  Radio,
  Activity as Pulse,
  Search as Lens,
  Settings2,
  FolderInput,
  X,
  SlidersHorizontal,
  Bell,
  Bookmark,
} from 'lucide-react'
import type { Api } from './api'
import type { User, ItemDetail, Section } from './types'
import './tools.css'

const Missing = lazy(() => import('./Missing'))
const Watchlist = lazy(() => import('./Watchlist'))
const SaveItem = lazy(() => import('./Watchlist').then((m) => ({ default: m.SaveItem })))
const Integrations = lazy(() => import('./Integrations'))
const Lists = lazy(() => import('./Lists'))
const TvActions = lazy(() => import('./TvActions'))
const PlaybackSettings = lazy(() => import('./PlaybackSettings'))
const Naming = lazy(() => import('./Naming'))
const RenameItem = lazy(() => import('./Naming').then((m) => ({ default: m.RenameItem })))
const Tracks = lazy(() => import('./Tracks'))
const MediaFiles = lazy(() => import('./MediaFiles'))
const Connections = lazy(() => import('./Connections'))
const Enrich = lazy(() => import('./Enrich'))
const Related = lazy(() => import('./Related'))
const Versions = lazy(() => import('./Versions'))
const MovieVersions = lazy(() => import('./Versions').then((m) => ({ default: m.MovieVersions })))
const Review = lazy(() => import('./Review'))
const Formats = lazy(() => import('./Formats'))
const Tags = lazy(() => import('./Tags'))
const ItemTags = lazy(() => import('./Tags').then((m) => ({ default: m.ItemTags })))
const Recommendations = lazy(() => import('./Recommendations'))
const Home = lazy(() => import('./Home'))
const Calendar = lazy(() => import('./Calendar'))
const System = lazy(() => import('./System'))
const Prowlarr = lazy(() => import('./Prowlarr'))
const Account = lazy(() => import('./Account'))
const Discover = lazy(() => import('./Discover'))
const Activity = lazy(() => import('./Activity'))
const Admin = lazy(() => import('./Admin'))
const Search = lazy(() => import('./Search'))
const Imports = lazy(() => import('./Imports'))
export const pages = {
  'Overview': LayoutGrid,
  'Missing': CircleDashed,
  'Tracks': Music2,
  'Watchlist': BookMarked,
  'For you': Heart,
  'Calendar': CalendarDays,
  'Activity': Pulse,
  'Discover': Compass,
  'Releases': Lens,
  'Imports': FolderInput,
  'Tags': TagIcon,
  'Formats': Sliders,
  'Connections': Link2,
  'Naming': FilePenLine,
  'Playback': MonitorPlay,
  'Versions': Copy,
  'Lists': ListPlus,
  'Review': ListFilter,
  'Settings': Settings2,
  'Prowlarr': Radio,
  'Integrations': Cable,
  'System': HardDrive,
  'Account': SlidersHorizontal,
}
export type Page = keyof typeof pages
export type Context = {
  request: Api
  writable: boolean
  user: User
  jobs: boolean
  enabled: Section[]
  refresh: () => void
}

export const groups: Record<string, Page[]> = {
  Library: ['Overview', 'Missing', 'Tracks', 'For you', 'Watchlist', 'Calendar', 'Activity'],
  Manage: ['Discover', 'Releases', 'Imports', 'Lists', 'Review', 'Tags'],
  Server: [
    'Settings',
    'Formats',
    'Naming',
    'Playback',
    'Versions',
    'Connections',
    'Prowlarr',
    'Integrations',
    'System',
  ],
  Account: ['Account'],
}

export function toolRoute(part: string, slug: string, admin: boolean) {
  if (part !== 'tools') return
  return Object.entries(groups)
    .filter(([name]) => admin || name === 'Library' || name === 'Account')
    .flatMap(([, keys]) => keys)
    .find((key) => toolSlug(key) === slug)
}

export function toolSlug(page: Page) {
  return page.toLowerCase().replaceAll(' ', '-')
}

export function ToolPage({ context, page }: { context: Context; page: Page }) {
  const { request, writable, user } = context
  const open = (section: Section, id: string) => {
    location.hash = '/' + section + '/' + id
  }
  return (
    <div className="workspace">
      <div className="ws-body" key={page}>
        <Suspense fallback={<p role="status">Loading…</p>}>
          {page === 'Missing' && <Missing context={context} open={open} />}
          {page === 'Tracks' && (
            <Tracks
              request={request}
              writable={writable}
              user={user}
              open={open}
              close={() => {
                location.hash = '/albums'
              }}
            />
          )}
          {page === 'Overview' && <Home context={context} />}
          {page === 'Watchlist' && (
            <Watchlist request={request} writable={writable} user={user} open={open} />
          )}
          {page === 'Calendar' && <Calendar request={request} open={open} />}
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
          {page === 'System' && user.isAdmin && <System request={request} writable={writable} />}
          {page === 'Prowlarr' && user.isAdmin && (
            <Prowlarr request={request} writable={writable} />
          )}
          {page === 'Activity' && <Activity request={request} writable={writable} user={user} />}
          {page === 'Account' && <Account request={request} writable={writable} user={user} />}
          {page === 'Discover' && user.isAdmin && (
            <Discover request={request} writable={writable} refresh={context.refresh} />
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
          {page === 'Settings' && user.isAdmin && <Admin request={request} writable={writable} />}
        </Suspense>
      </div>
    </div>
  )
}

type ItemProps = { context: Context; item: ItemDetail; section: Section }

function ManageTools({ context, item, section }: ItemProps) {
  const { request, writable, refresh } = context
  const creator = section === 'authors' || section === 'artists'
  const video = section === 'movies' || section === 'tvshows'
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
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
  return (
    <>
      {writable && !creator && (
        <button disabled={busy} aria-pressed={item.requested} onClick={() => change('requested')}>
          <Bookmark />
          {item.requested ? 'Clear library request' : 'Request for library'}
        </button>
      )}
      {writable && (creator || video) && (
        <button disabled={busy} aria-pressed={item.monitored} onClick={() => change('monitored')}>
          <Bell />
          {item.monitored ? 'Unfollow' : 'Follow'}
        </button>
      )}
      {error && <p role="alert">{error}</p>}
      <Suspense fallback={<p role="status">Loading management tools…</p>}>
        {!creator && <MediaFiles {...props} />}
        {writable && <Enrich {...props} />}
        {writable && section === 'tvshows' && (
          <TvActions request={request} writable={writable} item={item} />
        )}
        {writable && (video || creator) && <RenameItem {...props} />}
        {writable && <ItemTags {...props} />}
        {video && (
          <MovieVersions
            request={request}
            writable={writable}
            movieId={item.id}
            tv={section === 'tvshows'}
          />
        )}
      </Suspense>
    </>
  )
}

function ItemActions({ context, item, section, releases }: ItemProps & { releases: () => void }) {
  const { request, writable, user } = context
  const creator = section === 'authors' || section === 'artists'
  const manage = user.isAdmin && (writable || !creator)
  const panel = useId()
  // Defer admin imports until first use, then preserve drafts across toggles.
  const [expanded, toggle] = useState<boolean>()
  return (
    <>
      <div className="item-actions">
        {!creator && (
          <Suspense>
            <SaveItem
              request={request}
              writable={writable}
              user={user}
              item={item}
              section={section}
            />
          </Suspense>
        )}
        {user.isAdmin && (
          <button onClick={releases}>
            <Lens />
            Find releases
          </button>
        )}
        {manage && (
          <>
            <button
              className="item-manage"
              aria-controls={panel}
              aria-expanded={!!expanded}
              onClick={() => toggle(!expanded)}
            >
              Manage <ChevronDown />
            </button>
            <div
              className="item-tools"
              role="group"
              aria-label="Manage library item"
              id={panel}
              hidden={!expanded}
            >
              {expanded !== undefined && (
                <ManageTools context={context} item={item} section={section} />
              )}
            </div>
          </>
        )}
      </div>
      {(section === 'movies' || section === 'tvshows') && (
        <Suspense>
          <Related request={request} writable={writable} item={item} section={section} />
        </Suspense>
      )}
    </>
  )
}

export function Tools({ context, item, section }: ItemProps) {
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    if (!open) return
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [open])
  function close() {
    setOpen(false)
    context.refresh()
  }
  return (
    <>
      <ItemActions
        key={section + item.id}
        context={context}
        item={item}
        section={section}
        releases={() => setOpen(true)}
      />
      {open &&
        context.user.isAdmin &&
        createPortal(
          <dialog
            className="workspace"
            aria-label="Find releases"
            ref={ref}
            onCancel={(event) => {
              event.stopPropagation()
              if (event.target === event.currentTarget) close()
            }}
          >
            <div className="ws-head">
              <strong>Find releases</strong>
              <button className="icon" aria-label="Close releases" onClick={close}>
                <X />
              </button>
            </div>
            <div className="ws-body">
              <Suspense fallback={<p role="status">Loading…</p>}>
                <Search
                  request={context.request}
                  writable={context.writable}
                  initialQuery={[item.creator?.title, item.title, item.year]
                    .filter(Boolean)
                    .join(' ')}
                  target={{ section, id: item.id }}
                />
              </Suspense>
            </div>
          </dialog>,
          document.body
        )}
    </>
  )
}
