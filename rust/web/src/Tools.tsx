import { lazy, Suspense, useState, useLayoutEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import {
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

const Watchlist = lazy(() => import('./Watchlist'))
const SaveItem = lazy(() => import('./Watchlist').then((m) => ({ default: m.SaveItem })))
const Integrations = lazy(() => import('./Integrations'))
const Lists = lazy(() => import('./Lists'))
const TvActions = lazy(() => import('./TvActions'))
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
const pages = {
  'Overview': LayoutGrid,
  'Watchlist': BookMarked,
  'For you': Heart,
  'Calendar': CalendarDays,
  'Activity': Pulse,
  'Discover': Compass,
  'Releases': Lens,
  'Imports': FolderInput,
  'Tags': TagIcon,
  'Formats': Sliders,
  'Versions': Copy,
  'Lists': ListPlus,
  'Review': ListFilter,
  'Settings': Settings2,
  'Prowlarr': Radio,
  'Integrations': Cable,
  'System': HardDrive,
  'Account': SlidersHorizontal,
}
type Page = keyof typeof pages
type Context = { request: Api; writable: boolean; user: User; jobs: boolean; refresh: () => void }

function Workspace({
  context,
  initial,
  query,
  close,
  target,
}: {
  target?: { section: Section; id: string }
  context: Context
  initial: Page
  query: string
  close: () => void
}) {
  const ref = useRef<HTMLDialogElement>(null)
  const [page, setPage] = useState(initial)
  useLayoutEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  const { request, writable, user, jobs } = context
  const groups: Record<string, Page[]> = {
    Library: ['Overview', 'For you', 'Watchlist', 'Calendar', 'Activity'],
    Manage: ['Discover', 'Releases', 'Imports', 'Lists', 'Review', 'Tags'],
    Server: ['Settings', 'Formats', 'Versions', 'Prowlarr', 'Integrations', 'System'],
    Account: ['Account'],
  }
  const visible = Object.entries(groups).filter(
    ([name]) => user.isAdmin || name === 'Library' || name === 'Account'
  )
  const open = (section: Section, id: string) => {
    close()
    location.hash = '/' + section + '/' + id
  }
  return createPortal(
    <dialog className="workspace" aria-label="Library tools" ref={ref} onCancel={close}>
      <div className="ws-head">
        <strong>Library tools</strong>
        <small>{writable ? (jobs ? 'Monitoring on' : 'Manual mode') : 'Read only'}</small>
        <button className="icon" aria-label="Close tools" onClick={close}>
          <X />
        </button>
      </div>
      <select
        className="ws-select"
        aria-label="Tool"
        value={page}
        onChange={(e) => setPage(e.target.value as Page)}
      >
        {visible.map(([name, keys]) => (
          <optgroup key={name} label={name}>
            {keys.map((key) => (
              <option key={key}>{key}</option>
            ))}
          </optgroup>
        ))}
      </select>
      <div className="ws-nav">
        {visible.flatMap(([name, keys]) =>
          keys.map((key) => {
            const Icon = pages[key]
            return (
              <button
                key={key}
                data-group={name.toLowerCase()}
                aria-pressed={page === key}
                onClick={() => setPage(key)}
              >
                <Icon />
                {key}
              </button>
            )
          })
        )}
      </div>
      <div className="ws-body" key={page}>
        <Suspense fallback={<p role="status">Loading…</p>}>
          {page === 'Overview' && <Home request={request} user={user} open={open} />}
          {page === 'Watchlist' && (
            <Watchlist request={request} writable={writable} user={user} open={open} />
          )}
          {page === 'Calendar' && <Calendar request={request} open={open} />}
          {page === 'For you' && (
            <Recommendations request={request} writable={writable} user={user} />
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
            <Search request={request} writable={writable} initialQuery={query} target={target} />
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
    </dialog>,
    document.body
  )
}

export function Tools({
  context,
  item,
  section,
}: {
  context: Context
  item?: ItemDetail
  section?: Section
}) {
  const [open, setOpen] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const creator = section === 'authors' || section === 'artists'
  async function change(field: 'monitored' | 'requested') {
    if (!item || !section) return
    setBusy(true)
    setError('')
    try {
      await context.request(section + '/' + item.id, { [field]: !item[field] }, undefined, 'PUT')
      context.refresh()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Update failed.')
    } finally {
      setBusy(false)
    }
  }
  return (
    <>
      {item && section && !creator && (
        <Suspense>
          <SaveItem
            request={context.request}
            writable={context.writable}
            user={context.user}
            item={item}
            section={section}
          />
        </Suspense>
      )}
      {item ? (
        context.user.isAdmin && (
          <div className="item-tools">
            {context.writable && !creator && (
              <button
                disabled={busy}
                aria-pressed={item.requested}
                onClick={() => change('requested')}
              >
                <Bookmark />
                {item.requested ? 'Clear library request' : 'Request for library'}
              </button>
            )}
            {context.writable && (creator || section === 'movies' || section === 'tvshows') && (
              <button
                disabled={busy}
                aria-pressed={item.monitored}
                onClick={() => change('monitored')}
              >
                <Bell />
                {item.monitored ? 'Unfollow' : 'Follow'}
              </button>
            )}
            <button onClick={() => setOpen(true)}>
              <Lens />
              Find releases
            </button>
            {context.writable && context.user.isAdmin && section && (
              <Suspense>
                <ItemTags
                  request={context.request}
                  writable={context.writable}
                  item={item}
                  section={section}
                />
              </Suspense>
            )}
            {section === 'tvshows' && (
              <Suspense>
                <TvActions request={context.request} writable={context.writable} item={item} />
              </Suspense>
            )}
            {section === 'movies' && (
              <Suspense>
                <MovieVersions
                  request={context.request}
                  writable={context.writable}
                  movieId={item.id}
                />
              </Suspense>
            )}
            {error && <p role="alert">{error}</p>}
          </div>
        )
      ) : (
        <button
          aria-label="Library tools"
          title="Library tools"
          className="icon"
          onClick={() => setOpen(true)}
        >
          <SlidersHorizontal />
        </button>
      )}
      {open && (
        <Workspace
          target={item && section ? { section, id: item.id } : undefined}
          initial={item ? 'Releases' : 'Overview'}
          context={context}
          query={[item?.creator?.title, item?.title, item?.year].filter(Boolean).join(' ')}
          close={() => {
            setOpen(false)
            context.refresh()
          }}
        />
      )}
    </>
  )
}
