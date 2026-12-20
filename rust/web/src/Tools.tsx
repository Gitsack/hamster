import { lazy, Suspense, useId, useRef, useState } from 'react'
import { ReleaseDialog } from './ReleaseDialog'
import { Search as Lens, Bell, Bookmark, Ellipsis } from 'lucide-react'
import type { Page } from './navigation'
export type { Page } from './navigation'
import type { Api } from './api'
import type { User, ItemDetail, Section } from './types'
import './tools.css'
import { SettingsOverview, SettingsTabs, DiscoverySettings, settingsArea } from './Settings'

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
const LibrarySearch = lazy(() => import('./LibrarySearch'))
const ActivityNavigation = lazy(() =>
  import('./Activity').then((m) => ({ default: m.ActivityNavigation }))
)
const Activity = lazy(() => import('./Activity'))
const Admin = lazy(() => import('./Admin'))
const Search = lazy(() => import('./Search'))
const Imports = lazy(() => import('./Imports'))
export type Context = {
  request: Api
  writable: boolean
  user: User
  jobs: boolean
  enabled: Section[]
  refresh: () => void
}

export function ToolPage({ context, page }: { context: Context; page: Page }) {
  const { request, writable, user } = context
  const open = (section: Section, id: string) => {
    location.hash = '/' + section + '/' + id
  }
  return (
    <div className="workspace">
      <div className="ws-body" data-settings={!!settingsArea(page)} key={page}>
        {user.isAdmin && <SettingsTabs page={page} />}
        <Suspense fallback={<p role="status">Loading…</p>}>
          {user.isAdmin && (page === 'Imports' || page === 'Review') && (
            <ActivityNavigation user={user} tab="Imports" />
          )}
          {page === 'Missing' && <Missing context={context} open={open} />}
          {page === 'Tracks' && (
            <Tracks request={request} writable={writable} user={user} open={open} />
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
            <Discover
              userId={user.id}
              enabled={context.enabled}
              request={request}
              writable={writable}
              refresh={context.refresh}
            />
          )}
          {page === 'Discover' && !user.isAdmin && <LibrarySearch context={context} />}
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
          {user.isAdmin && (
            <>
              {page === 'Settings' && <SettingsOverview />}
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
                <Admin request={request} writable={writable} sections={['users']} />
              )}
              {page === 'Indexers' && (
                <Admin request={request} writable={writable} sections={['indexers']} />
              )}
              {page === 'Download clients' && (
                <Admin request={request} writable={writable} sections={['downloadclients']} />
              )}
            </>
          )}
        </Suspense>
      </div>
    </div>
  )
}

type ItemProps = { context: Context; item: ItemDetail; section: Section }

function ItemTools({ context, item, section }: ItemProps) {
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
  const menuId = useId()
  const trigger = useRef<HTMLButtonElement>(null)
  const [loaded, setLoaded] = useState(false)
  return (
    <>
      {writable && (creator || video) && (
        <button
          className="detail-icon"
          disabled={busy}
          aria-pressed={item.monitored}
          aria-label={item.monitored ? 'Unfollow' : 'Follow'}
          title={item.monitored ? 'Unfollow' : 'Follow'}
          onClick={() => change('monitored')}
        >
          <Bell />
        </button>
      )}
      {error && <p role="alert">{error}</p>}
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
        id={menuId}
        popover="auto"
        role="group"
        aria-label="More actions"
        onBeforeToggle={(e) => {
          if (e.newState !== 'open') return
          setLoaded(true)
          const rect = trigger.current!.getBoundingClientRect()
          const above = rect.bottom > innerHeight - 310 && rect.top > innerHeight - rect.bottom
          const menu = e.currentTarget.style
          menu.right = Math.max(12, innerWidth - rect.right) + 'px'
          menu.top = above ? 'auto' : rect.bottom + 6 + 'px'
          menu.bottom = above ? innerHeight - rect.top + 6 + 'px' : 'auto'
          menu.maxHeight = Math.max(80, (above ? rect.top : innerHeight - rect.bottom) - 18) + 'px'
        }}
        onClick={(e) => {
          if ((e.target as Element).closest('button[aria-haspopup="dialog"]'))
            e.currentTarget.hidePopover()
        }}
      >
        {writable && !creator && (
          <button disabled={busy} aria-pressed={item.requested} onClick={() => change('requested')}>
            <Bookmark />
            {item.requested ? 'Clear library request' : 'Request for library'}
          </button>
        )}

        {error && <p role="alert">{error}</p>}
        {loaded && (
          <Suspense fallback={<p role="status">Loading file tools…</p>}>
            {!creator && <MediaFiles {...props} />}
            {writable && <Enrich {...props} />}
            {writable && section === 'tvshows' && (
              <TvActions request={request} writable={writable} item={item} />
            )}
            {writable && (video || creator) && <RenameItem {...props} />}
            {video && (
              <MovieVersions
                request={request}
                writable={writable}
                movieId={item.id}
                tv={section === 'tvshows'}
              />
            )}
            {writable && <ItemTags {...props} />}
          </Suspense>
        )}
      </div>
    </>
  )
}

export function Tools({ context, item, section }: ItemProps) {
  const { request, writable, user } = context
  const creator = section === 'authors' || section === 'artists'
  const [open, setOpen] = useState(false)
  return (
    <div className="item-actions" role="group" aria-label="Library actions">
      {user.isAdmin && (
        <button className="find-releases" aria-haspopup="dialog" onClick={() => setOpen(true)}>
          <Lens />
          Find releases
        </button>
      )}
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
        <>
          {(writable || !creator) && <ItemTools context={context} item={item} section={section} />}
          {open && (
            <ReleaseDialog
              request={request}
              writable={writable}
              initialQuery={[item.creator?.title, item.title, item.year].filter(Boolean).join(' ')}
              target={{ section, id: item.id }}
              close={() => {
                setOpen(false)
                context.refresh()
              }}
            />
          )}
        </>
      )}
    </div>
  )
}
