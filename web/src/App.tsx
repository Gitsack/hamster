import { preference } from './preferences'
import { sorted, views as viewNames } from './sort'
import { skipToken, useQuery } from '@tanstack/react-query'
import { StreamingBadges } from './StreamingBadges'
import { BulkBar } from './BulkEdit'
import { toggleRange } from './selection'
import { DownloadIndicator } from './DownloadSummary'
import { CoverAction } from './CoverAction'
import { formatDate } from './formatDate'
import { LoadFailure, useLoadFailure } from './LoadFailure'
import { ApiError } from './apiError'
import { CatalogCover } from './CatalogCover'
import { useSort } from './useSort'
import { usePhone } from './usePhone'
import { useOverflow } from './useOverflow'
import {
  Fragment,
  Suspense,
  lazy,
  useLayoutEffect,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import {
  ArrowDownToLine,
  LibraryBig,
  ArrowLeft,
  Plus,
  Check,
  CheckCircle2,
  ChevronDown,
  CircleDashed,
  ChevronRight,
  CircleDot,
  FolderSearch,
  LayoutGrid,
  Grid3x3,
  SlidersHorizontal,
  SquareCheck,
  List,
  LogIn,
  LogOut,
  PanelLeft,
  Menu,
  RefreshCw,
  Star,
  X,
} from 'lucide-react'
import { HamsterIcon } from './HamsterIcon'
import type { LibraryItem, ItemDetail, Props, ScanPreview, Section } from './types'
import './app.css'
import './library.css'
import { Sheet } from './Sheet'
import Episodes from './Episodes'
import { RefreshShow } from './TvRemoval'
import { OpenReports, ReportItem, useOpenReports } from './ReportProblem'
import { DetailHero } from './DetailHero'
import SimilarTitles from './Related'
import { SettingsFinder } from './SettingsFinder'
import { TabBar } from './TabBar'
import { Availability } from './Availability'
import { settingsArea, settingsGroups, titleFor } from './Settings'
import { ToolPage, ItemFiles, ItemTags, EditionActions } from './Tools'
import { pageHref, pages, type Page } from './navigation'
import { useSetup } from './SetupChecklist'
import './sidebar.css'
import './tabs.css'
import { Playback, MediaActions, PlayCollection, ReadButton } from './Player'
import { ShowActions } from './ShowPlayback'
import { asDetail, type RecordData } from './catalog'
import './tab-bar.css'

import {
  sections,
  Heading,
  LibraryFilter,
  LibrarySort,
  LibraryRefinements,
  activeFilters,
  Choice,
  PickForMe,
} from './LibraryControls'
import {
  chosenView,
  defaultGroup,
  filterFields,
  matchesFilters,
  savedView,
  type Filters,
} from './libraryFilters'
import Tracks from './Tracks'
import { activeKind, detailTitle, isSeries, kindChoices, kindLabels } from './kinds'
import { artworkBox, artworkUrl } from './artwork'
import { useWatchStates, WatchedMark, WatchedToggle } from './WatchedControls'
import { unwatched, type WatchState } from './watched'

const Reader = lazy(() => import('./Reader'))
// Back is safe only after moving inside the app. A shared link has nothing before it.
let moved = false
addEventListener('hashchange', () => (moved = true))

type Navigation = Pick<Props, 'section' | 'navigate'>

const TitleHistory = lazy(() => import('./TitleHistory'))

function isCreator(section: Section) {
  return section === 'authors' || section === 'artists'
}

/** The library to return to: the last one shown, while it is still enabled. */
function useLastLibrary({ section, enabled, page }: Pick<Props, 'section' | 'enabled' | 'page'>) {
  const [last, setLast] = useState<Section | 'tracks'>()
  const here = !page ? section : page === 'Tracks' ? 'tracks' : undefined
  if (here && here !== last) setLast(here)
  if (last && enabled?.includes(last === 'tracks' ? 'albums' : last))
    return last === 'tracks' ? '#/tools/tracks' : '#/' + last
  return '#/' + (enabled?.find((s) => s !== 'authors' && s !== 'artists') ?? 'movies')
}

function LibraryNav({
  library,
  user,
  page,
  close,
  logout,
  reports,
}: Pick<Props, 'page'> & {
  reports: number
  library: string
  user: NonNullable<Props['user']>
  close: () => void
  logout: () => void
}) {
  const area = settingsArea(page)
  const settings = user.isAdmin && (page === 'Settings' || !!area)
  const returnTo = useRef('#/tools/overview')
  useLayoutEffect(() => {
    if (!settings) returnTo.current = location.hash || '#/tools/overview'
  })
  const profile = useQuery<Pick<typeof user, 'fullName'>>({
    queryKey: ['profile', user.id],
    queryFn: skipToken,
  })
  const accountAction = user.localAccess ? 'Sign in with a password' : 'Sign out'
  const name = profile.data ? profile.data.fullName : user.fullName
  function link(key: Page, active = page === key, label = titleFor(key)) {
    const Icon = pages[key]
    return (
      <a
        key={key}
        href={pageHref(key)}
        title={label}
        aria-current={active ? 'page' : undefined}
        onClick={close}
      >
        <Icon />
        <span>{label}</span>
        {key === 'Activity' && <OpenReports count={reports} />}
      </a>
    )
  }
  return (
    <>
      <div className="sidebar-top">
        <a href="#/tools/overview" className="nav-brand" onClick={close}>
          <HamsterIcon />
          <span>
            Hamster<small>Media Library</small>
          </span>
        </a>
        <button className="icon drawer-close" aria-label="Close navigation" onClick={close}>
          <X />
        </button>
      </div>
      {settings ? (
        <nav key="settings" aria-label="Settings">
          <a className="nav-return" href={returnTo.current} onClick={close}>
            <ArrowLeft />
            Back to Hamster
          </a>
          {link('Settings', page === 'Settings', 'Overview')}
          {settingsGroups.map((group) => (
            <Fragment key={group.name}>
              <h2>{group.name}</h2>
              {group.items.map((item) => link(item.page, area?.page === item.page))}
            </Fragment>
          ))}
        </nav>
      ) : (
        <nav key="main" aria-label="Main">
          {link('Overview', page === 'Overview' || page === 'For you')}
          <a
            href={library}
            onClick={close}
            aria-current={!page || page === 'Tracks' || page === 'Missing' ? 'page' : undefined}
          >
            <LibraryBig />
            Library
          </a>
          {link('Watchlist', page === 'Watchlist' || (user.isAdmin && page === 'Requests'))}
          {!user.isAdmin && link('Requests')}
          {link('Calendar')}
          {link('Discover', page === 'Discover' || page === 'Releases')}
          {link('Activity', page === 'Activity' || page === 'Review' || page === 'Imports')}
          {user.isAdmin && <div className="nav-settings">{link('Settings')}</div>}
        </nav>
      )}
      <div className="sidebar-foot">
        <a
          className="account-trigger"
          href="#/tools/account"
          aria-current={page === 'Account' ? 'page' : undefined}
          title="Profile settings"
          onClick={close}
        >
          <span className="avatar" aria-hidden="true">
            {(name || user.email).slice(0, 1).toUpperCase()}
          </span>
          <span>
            {name || user.email}
            <small>
              {user.localAccess
                ? 'Local access'
                : name
                  ? user.email
                  : user.isAdmin
                    ? 'Administrator'
                    : 'Member'}
            </small>
          </span>
        </a>
        <button
          className="icon"
          aria-label={accountAction}
          title={accountAction}
          onClick={() => {
            close()
            logout()
          }}
        >
          {user.localAccess ? <LogIn /> : <LogOut />}
        </button>
      </div>
    </>
  )
}

function LibraryTabs({ section, enabled, page }: Pick<Props, 'section' | 'enabled' | 'page'>) {
  const active =
    page === 'Missing'
      ? 'missing'
      : page === 'Tracks' || section === 'artists'
        ? 'albums'
        : section === 'authors'
          ? 'books'
          : section
  return (
    <div className="library-toolbar">
      <nav className="section-tabs media-tabs" aria-label="Library">
        {(['movies', 'tvshows', 'albums', 'books'] as const)
          .filter((key) => !enabled || enabled.includes(key))
          .map((key) => {
            const { icon: Icon, label } = sections[key]
            return (
              <a key={key} href={'#/' + key} aria-current={active === key ? 'page' : undefined}>
                <Icon />
                {key === 'albums' ? 'Music' : label}
              </a>
            )
          })}
        <a href="#/tools/missing" aria-current={active === 'missing' ? 'page' : undefined}>
          <CircleDashed />
          Missing
        </a>
      </nav>
    </div>
  )
}

function message(error: unknown) {
  return error instanceof Error ? error.message : 'Something went wrong. Please try again.'
}

export function Brand() {
  return (
    <strong className="brand">
      <HamsterIcon />
      Hamster
    </strong>
  )
}

function Login({ login, error }: Pick<Props, 'login' | 'error'>) {
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  return (
    <main className="login">
      <form
        onSubmit={async (event) => {
          event.preventDefault()
          const data = new FormData(event.currentTarget)
          setFailure('')
          setBusy(true)
          try {
            await login(String(data.get('email')).trim(), String(data.get('password')))
          } catch (err) {
            setFailure(message(err))
          } finally {
            setBusy(false)
          }
        }}
      >
        <div className="line">
          <Brand />
        </div>
        <h1>Sign in to your library</h1>
        <label>
          Email
          <input name="email" type="email" autoComplete="username" required />
        </label>
        <label>
          Password
          <input name="password" type="password" autoComplete="current-password" required />
        </label>
        {(failure || error) && <p role="alert">{failure || error?.message}</p>}
        <button className="primary" disabled={busy}>
          {busy ? 'Signing in…' : 'Sign in'}
        </button>
      </form>
    </main>
  )
}

function Poster({ movie, section }: { movie: LibraryItem; section: Section }) {
  // A comic or magazine series has a cover, not a portrait.
  const art = isSeries(movie.kind) ? 'books' : section
  const Icon = sections[art].icon
  const [failed, setFailed] = useState('')
  const src = artworkUrl(movie.posterUrl, 'thumb')
  const box = ['albums', 'artists', 'authors'].includes(art)
    ? artworkBox.square
    : artworkBox.poster
  return (
    <span className="poster" data-art={art} aria-hidden="true">
      {src && src !== failed ? (
        <img
          alt=""
          src={src}
          width={box.width}
          height={box.height}
          loading="lazy"
          decoding="async"
          referrerPolicy="no-referrer"
          onLoad={(e) => {
            if (e.currentTarget.naturalWidth <= 2) setFailed(src)
          }}
          onError={() => setFailed(src)}
        />
      ) : (
        <Icon />
      )}
    </span>
  )
}

function duration(minutes: number | null) {
  if (!minutes) return ''
  return [minutes >= 60 && Math.floor(minutes / 60) + 'h', minutes % 60 && (minutes % 60) + 'm']
    .filter(Boolean)
    .join(' ')
}

// The queue only holds transfers this user may see, so a member's request shows
// its progress and someone else's stays "Requested".
function TransferStatus({ transfer, title }: { transfer: Transfer; title: string }) {
  const { status } = transfer
  const label = status[0].toUpperCase() + status.slice(1)
  return (
    <span className="availability partial transfer-status">
      <ArrowDownToLine />
      <span>
        {label}
        {status === 'downloading' && ' · ' + Math.round(transfer.progress) + '%'}
      </span>
      <progress aria-label={'Download progress for ' + title} max={100} value={transfer.progress} />
    </span>
  )
}

function searchWords(value: string) {
  return value.toLowerCase().normalize('NFKD').replace(/\p{M}/gu, '').replace(/ß/g, 'ss')
}

function Related({
  item,
  navigate,
  section,
  context,
}: Navigation & { item: ItemDetail; context?: Props['context'] }) {
  const [group, setGroup] = useState('')
  const [query, setQuery] = useState('')
  const [available, setAvailable] = useState(false)
  const [limit, setLimit] = useState(40)
  const all = item.rows ?? []
  const manageSeries =
    section === 'authors' && isSeries(item.kind) && context?.writable && context.user.isAdmin
  if (!all.length && !manageSeries) return null
  const groups = [...new Set(all.map((row) => row.group).filter(Boolean))]
  const words = searchWords(query.trim()).split(/\s+/)
  const matches = all.filter((row) => {
    if ((group && row.group !== group) || (available && !row.available)) return false
    if (!query) return true
    const haystack = searchWords([row.title, row.meta, row.group].join(' '))
    return words.every((word) => haystack.includes(word))
  })
  const title =
    section === 'albums'
      ? 'Tracks'
      : section === 'artists'
        ? 'Albums'
        : section === 'books'
          ? 'Parts'
          : item.kind === 'manga'
            ? 'Volumes'
            : isSeries(item.kind)
              ? 'Issues'
              : 'Books'
  return (
    <section className="work-list" aria-label={title}>
      <div className="work-heading">
        <h2>
          {title}{' '}
          <small>
            {matches.length === all.length ? all.length : matches.length + ' of ' + all.length}
          </small>
        </h2>
        {manageSeries && (
          <Suspense fallback={null}>
            <EditionActions
              request={context.request}
              item={item}
              section={section}
              refresh={context.refresh}
            />
          </Suspense>
        )}
        {groups.length > 1 && (
          <select
            aria-label="Disc"
            value={group}
            onChange={(event) => {
              setGroup(event.target.value)
              setLimit(40)
            }}
          >
            <option value="">All discs</option>
            {groups.map((name) => (
              <option key={name}>{name}</option>
            ))}
          </select>
        )}
      </div>
      {all.length > 8 && (
        <div className="work-search">
          <input
            type="search"
            aria-label={'Search ' + title.toLowerCase()}
            placeholder={'Search ' + title.toLowerCase()}
            value={query}
            onChange={(event) => {
              setQuery(event.target.value)
              setLimit(40)
            }}
          />
          <button
            aria-pressed={available}
            onClick={() => {
              setAvailable(!available)
              setLimit(40)
            }}
          >
            <CheckCircle2 />
            On disk
          </button>
        </div>
      )}
      {!matches.length && (
        <p>
          {all.length
            ? 'No matching ' + title.toLowerCase() + '.'
            : 'No ' + title.toLowerCase() + ' yet.'}
        </p>
      )}
      <ul className="related">
        {matches.slice(0, limit).map((row, index) => {
          const target = row.target
          const content = (
            <>
              {row.available !== undefined && (
                <span
                  className={row.downloading ? 'partial' : row.available ? 'complete' : 'missing'}
                  role="img"
                  aria-label={
                    row.downloading ? 'Downloading' : row.available ? 'Available' : 'Missing'
                  }
                >
                  {row.downloading ? (
                    <CircleDot />
                  ) : row.available ? (
                    <CheckCircle2 />
                  ) : (
                    <CircleDashed />
                  )}
                </span>
              )}
              <span className="work-title">
                {target && <CatalogCover section={target.section} src={row.artwork} />}
                <span>{row.title}</span>
              </span>
              {row.meta && <small>{row.meta}</small>}
              {target && <ChevronRight />}
              {!target && <MediaActions item={item} row={row} />}
            </>
          )
          return (
            <li
              key={target?.id ?? row.group + '-' + row.title + '-' + index}
              className={row.readerFile && 'readable'}
            >
              {!group && row.group && matches[index - 1]?.group !== row.group && (
                <h4>{row.group}</h4>
              )}
              {target ? (
                <button className="entry" onClick={() => navigate(target.section, target.id)}>
                  {content}
                </button>
              ) : (
                <div className="entry">{content}</div>
              )}
              {target && row.readerFile && (
                <ReadButton row book={target.id} file={row.readerFile} title={row.title} />
              )}
            </li>
          )
        })}
      </ul>
      {matches.length > limit && (
        <button className="more" onClick={() => setLimit(limit + 40)}>
          Show more ({matches.length - limit} remaining)
        </button>
      )}
    </section>
  )
}

function Details({
  id,
  movie,
  detail,
  request,
  actions,
  context,
  section,
  navigate,
  reading,
}: Navigation & {
  context?: Props['context']
  id: string
  reading: boolean
  movie?: LibraryItem
  request?: Props['api']
  detail: Props['detail']
  actions?: Props['actions']
}) {
  const [item, setItem] = useState<ItemDetail>()
  const [error, setError] = useState('')
  const [gone, setGone] = useState(false)
  const [attempt, retry] = useState(0)
  const watch = useWatchStates(section, context)
  const transfer = useTransfers(section, context).get(id)
  useEffect(() => {
    let active = true
    setError('')
    detail(id)
      .then((result) => {
        if (active) setItem(result)
      })
      .catch((err) => {
        if (!active) return
        setGone(err?.status === 404)
        setError(message(err))
      })
    return () => {
      active = false
    }
  }, [detail, id, attempt])
  const data = item ?? movie
  if (!data)
    return error ? (
      <p className="detail-pending" role="alert">
        {error}{' '}
        {gone ? (
          <button onClick={() => navigate(section)}>Back to library</button>
        ) : (
          <button onClick={() => retry(attempt + 1)}>Retry</button>
        )}
      </p>
    ) : (
      <p className="detail-pending" role="status">
        Loading details…
      </p>
    )
  const creator = data.creator
  const facts = [...(item?.facts ?? [])]
  if (isCreator(section) || section === 'movies' || section === 'tvshows')
    facts.push({ label: 'Following', value: data.monitored ? 'Yes' : 'No' })
  if (!isCreator(section)) facts.push({ label: 'Requested', value: data.requested ? 'Yes' : 'No' })
  if (data.addedAt)
    facts.push({ label: 'Added', value: formatDate(data.addedAt) })
  return (
    <>
      <RefreshShow.Provider
        value={(requestedSeasons) => {
          // Keep completed seasons out of a retry while the guide refetches.
          if (requestedSeasons?.length) {
            const confirmed = new Set(requestedSeasons)
            setItem(
              (previous) =>
                previous && {
                  ...previous,
                  rows: previous.rows?.map((row) =>
                    row.seasonNumber !== undefined && confirmed.has(row.seasonNumber)
                      ? { ...row, requested: true }
                      : row
                  ),
                }
            )
          }
          retry((n) => n + 1)
          context?.refresh()
        }}
      >
        <DetailHero
          section={section}
          libraryShow={section === 'tvshows'}
          art={isSeries(data.kind) ? 'books' : section}
          title={data.title}
          image={data.posterUrl}
          subtitle={
            creator ? (
              <button className="byline" onClick={() => navigate(creator.section, creator.id)}>
                {creator.title}
                <ChevronRight />
              </button>
            ) : (
              data.subtitle
            )
          }
          year={data.year}
          runtime={data.runtime}
          progress={data.progress}
          status={
            !isCreator(section) && (
              <>
                {(!transfer || data.hasFile) && <Availability movie={data} />}
                {transfer && <TransferStatus transfer={transfer} title={data.title} />}
              </>
            )
          }
          rating={data.rating}
          genres={data.genres}
          overview={data.overview}
          request={request}
          tmdbId={data.tmdbId}
          notice={
            context?.writable &&
            item && <ReportItem request={context.request} item={item} section={section} />
          }
          contents={
            item &&
            (section === 'tvshows' ? (
              <Episodes
                context={context}
                jobs={context?.jobs}
                matching={
                  context?.writable &&
                  context.user.isAdmin && (
                    <Suspense fallback={null}>
                      <EditionActions
                        request={context.request}
                        item={item}
                        section={section}
                        refresh={context.refresh}
                      />
                    </Suspense>
                  )
                }
                item={item}
                request={context?.writable && context.user.isAdmin ? context.request : undefined}
              />
            ) : (
              <Related item={item} section={section} navigate={navigate} context={context} />
            ))
          }
          controls={(trailer) => (
            <>
              {item &&
                (section === 'tvshows' ? (
                  <ShowActions item={item} context={context} />
                ) : (
                  <MediaActions item={item} />
                ))}
              {item && request && section === 'artists' && item.rows?.some((r) => r.available) && (
                <PlayCollection
                  title={item.title}
                  load={() =>
                    Promise.all(
                      item.rows!.flatMap((row) =>
                        row.available && row.target
                          ? [
                              request<RecordData>(
                                'albums/' + encodeURIComponent(row.target.id)
                              ).then((album) => asDetail('albums', album)),
                            ]
                          : []
                      )
                    )
                  }
                />
              )}
              {section === 'movies' && context?.writable && item && watch && (
                <WatchedToggle
                  context={context}
                  kind="movie"
                  ids={[item.id]}
                  sources={[item.media?.src]}
                  watched={!!watch.get(item.id)?.watched}
                  name={item.title}
                />
              )}
              {trailer}
              {item && actions?.(item, section)}
            </>
          )}
        />
      </RefreshShow.Provider>
      {reading && item?.readerFile && request && (
        <Suspense fallback={null}>
          <Reader
            key={item.readerFile}
            file={item.readerFile}
            item={item}
            request={request}
            report={context?.writable}
            close={() => {
              if (moved) history.back()
              else location.replace('#/' + section + '/' + encodeURIComponent(id))
            }}
          />
        </Suspense>
      )}
      <dl className="library-facts">
        {facts.map(({ label, value }) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      {context?.user.isAdmin && context.writable && item && (
        <Suspense fallback={null}>
          <ItemTags request={context.request} writable item={item} section={section} />
        </Suspense>
      )}
      {context && item && <ItemFiles context={context} item={item} section={section} />}
      {context && item && (
        <Suspense fallback={null}>
          <TitleHistory
            request={context.request}
            user={context.user}
            item={item}
            section={section}
          />
        </Suspense>
      )}
      {request && item?.tmdbId && (section === 'movies' || section === 'tvshows') && (
        <SimilarTitles
          admin={!!context?.user.isAdmin}
          request={request}
          writable={!!context?.writable}
          item={item}
          section={section}
        />
      )}
      {error ? (
        <p role="alert">
          {error} <button onClick={() => retry(attempt + 1)}>Retry</button>
        </p>
      ) : (
        !item && <p role="status">Loading details…</p>
      )}
    </>
  )
}

function Scan({ roots, scan }: Pick<Props, 'roots' | 'scan'>) {
  const [folders, setFolders] = useState<Awaited<ReturnType<Props['roots']>>>()
  const [folder, setFolder] = useState('')
  const [lookup, setLookup] = useState(false)
  const [result, setResult] = useState<ScanPreview>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [attempt, retry] = useState(0)
  useEffect(() => {
    let active = true
    setError('')
    roots()
      .then((data) => {
        if (active) {
          setFolders(data)
          setFolder(data[0]?.id ?? '')
        }
      })
      .catch((err) => {
        if (active) setError(message(err))
      })
    return () => {
      active = false
    }
  }, [roots, attempt])
  return (
    <>
      <p>Inspect up to 100 video files without changing your library.</p>
      {!folders && !error && <p role="status">Loading folders…</p>}
      {folders?.length === 0 && <p>No movie folders found. Add one in Hamster settings.</p>}
      {folders && folders.length > 0 && (
        <form
          onSubmit={async (event) => {
            event.preventDefault()
            setBusy(true)
            setError('')
            setResult(undefined)
            try {
              setResult(await scan(folder, lookup))
            } catch (err) {
              setError(message(err))
            } finally {
              setBusy(false)
            }
          }}
        >
          <label>
            Movie folder
            <select
              value={folder}
              disabled={busy}
              onChange={(event) => {
                setFolder(event.target.value)
                setResult(undefined)
                setError('')
              }}
            >
              {folders.map((f) => (
                <option key={f.id} value={f.id}>
                  {f.name}
                </option>
              ))}
            </select>
          </label>
          <label className="check">
            <input
              type="checkbox"
              checked={lookup}
              disabled={busy}
              onChange={(e) => {
                setLookup(e.target.checked)
                setResult(undefined)
              }}
            />
            Send up to four titles and years to TMDB for matching
          </label>
          <button className="primary" disabled={busy}>
            {busy ? 'Scanning…' : 'Run preview'}
          </button>
        </form>
      )}
      {error && (
        <p role="alert">
          {error} {!folders && <button onClick={() => retry(attempt + 1)}>Retry</button>}
        </p>
      )}
      {result && (
        <>
          <p role="status">
            {result.files.length} files · {result.skipped} skipped
            {result.truncated && ' · Partial results'}
          </p>
          {lookup && (
            <p>
              {result.lookups} TMDB searches · {result.failures} failed
            </p>
          )}
          <ul className="matches">
            {result.files.map((file) => (
              <li key={file.path}>
                <strong>
                  {file.title} {file.year}
                </strong>
                <small>{file.path}</small>
                {file.tmdb && (
                  <span>
                    TMDB · {file.tmdb.title} (#{file.tmdb.id})
                  </span>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
    </>
  )
}

const queueFields = {
  movies: 'movieId',
  tvshows: 'tvShowId',
  albums: 'albumId',
  artists: 'artistId',
  books: 'bookId',
} as const
type Transfer = {
  id: string
  progress: number
  status: string
  media?: { tvShowId?: string }
} & Partial<Record<(typeof queueFields)[keyof typeof queueFields], string>>

function useTransfers(section: Section, context: Props['context']) {
  const { data } = useQuery({
    queryKey: ['dashboard-queue', context?.user.id],
    queryFn: ({ signal }) => context!.request<Transfer[]>('queue', undefined, signal),
    enabled: !!context && section !== 'authors',
    refetchInterval: 15000,
  })
  return useMemo(() => {
    const map = new Map<string, Transfer>()
    if (section !== 'authors')
      for (const entry of data ?? []) {
        const id =
          entry[queueFields[section]] ?? (section === 'tvshows' ? entry.media?.tvShowId : undefined)
        if (id && !map.has(id)) map.set(id, entry)
      }
    return map
  }, [section, data])
}

function sortDetail(movie: LibraryItem, sort: string, files: boolean) {
  if (files && movie.file)
    return [
      movie.file.format?.toUpperCase(),
      (Number(movie.file.size) / 1048576).toFixed(1) + ' MiB',
    ]
      .filter(Boolean)
      .join(' · ')
  const imported = sort === 'Recently Imported'
  if (imported || sort === 'Recently Added' || sort === 'Oldest Added') {
    const date = formatDate(imported ? movie.fileAddedAt : movie.addedAt)
    if (date) return (imported ? 'Imported ' : 'Added ') + date
  }
}

function LibraryCard({
  movie,
  section,
  sort,
  files,
  navigate,
  transfer,
  watch,
  picked,
  pick,
  context,
}: Navigation & {
  movie: LibraryItem
  watch?: WatchState
  picked?: boolean
  /** Set while selecting. The card then toggles instead of opening. */
  pick?: (id: string, range: boolean) => void
  sort: string
  files: boolean
  transfer?: Transfer
  context: Props['context']
}) {
  const request = context?.request
  const creator = isCreator(section)
  const subtitle = creator
    ? movie.progress
    : [
        movie.subtitle,
        movie.year,
        duration(movie.runtime),
      ]
        .filter(Boolean)
        .join(' · ')
  const seasons = movie.seasonCount
    ? movie.seasonCount + ' season' + (movie.seasonCount === 1 ? '' : 's')
    : ''
  // Covers have room for the numbers only. The noun stays in the title and for screen readers.
  const [, counted, noun] = (section === 'tvshows' && movie.progress?.match(/^(.*\d)( \D+)$/)) || []
  const extra = sortDetail(movie, sort, files)
  return (
    <div className="library-entry">
      <button
        className="movie"
        aria-haspopup={pick ? undefined : 'dialog'}
        aria-pressed={pick ? !!picked : undefined}
        onClick={(event) => (pick ? pick(movie.id, event.shiftKey) : navigate(section, movie.id))}
      >
        <Poster movie={movie} section={section} />
        {pick && <span className="library-check">{picked && <Check />}</span>}
        <span className="library-caption">
          <strong title={movie.title}>{movie.title}</strong>
          <span
            className="library-subtitle"
            title={[subtitle, seasons].filter(Boolean).join(' · ') || undefined}
          >
            {seasons ? (
              <>
                <span>{subtitle}</span>
                <span>{(subtitle && ' · ') + seasons}</span>
              </>
            ) : (
              subtitle || '—'
            )}
          </span>
          <WatchedMark state={watch} />
          {extra && (
            <span className="library-sort-value" title={files ? movie.file?.path : extra}>
              {extra}
            </span>
          )}
          {request && !!movie.tmdbId && (section === 'movies' || section === 'tvshows') && (
            <span className="library-offers">
              <StreamingBadges
                request={request}
                kind={section === 'movies' ? 'movie' : 'tv'}
                id={String(movie.tmdbId)}
                title={movie.title}
              />
            </span>
          )}
        </span>
        <span className="genres">
          {movie.genres.join(', ') || movie.seriesName || (creator ? movie.subtitle : movie.status)}
        </span>
        <span className="library-score">
          {Number(movie.rating) > 0 && (
            <span className="score">
              <Star />
              {Number(movie.rating).toFixed(1)}
            </span>
          )}
          {movie.progress && !creator && (
            <span title={movie.progress}>
              {counted ?? movie.progress}
              {noun && <span className="library-noun">{noun}</span>}
            </span>
          )}
        </span>
        {transfer ? (
          <span className="library-transfer">
            <span>
              {transfer.status === 'downloading'
                ? Math.round(transfer.progress) + '%'
                : transfer.status}
            </span>
            <progress aria-label="Download progress" max={100} value={transfer.progress} />
          </span>
        ) : creator ? (
          <span className="library-follow">{movie.monitored ? 'Following' : ''}</span>
        ) : (
          <Availability movie={movie} />
        )}
      </button>
      {context && !pick && (
        <div className="cover-actions">
          <CoverAction
            item={movie}
            section={section}
            context={context}
            transferId={transfer?.id}
            open={() => navigate(section, movie.id)}
          />
        </div>
      )}
    </div>
  )
}

type Group =
  | 'All'
  | 'Unwatched'
  | 'Downloading'
  | 'Available'
  | 'Partial'
  | 'Missing'
  | 'Monitored'
  | 'Unmonitored'
  | 'Requested'
const groups: Record<
  Group,
  (movie: LibraryItem, transfers: Map<string, Transfer>, watch?: Map<string, WatchState>) => boolean
> = {
  All: () => true,
  Unwatched: (movie, _, watch) => unwatched(movie, watch?.get(movie.id)),
  Downloading: (movie, transfers) => transfers.has(movie.id),
  Available: (movie) => movie.hasFile && !movie.partial,
  Partial: (movie) => !!movie.partial,
  Missing: (movie) => !movie.hasFile && !movie.partial,
  Monitored: (movie) => movie.monitored,
  Unmonitored: (movie) => !movie.monitored,
  Requested: (movie) => movie.requested,
}

const layouts = [
  { id: 'grid', label: 'Poster grid', icon: LayoutGrid },
  { id: 'compact', label: 'Compact grid', icon: Grid3x3 },
  { id: 'list', label: 'List view', icon: List },
] as const

type View = {
  query: string
  genre: string
  kind?: string
  filters: Filters
  group: Group
  limit: number
  scroll: number
}
type Views = Partial<Record<Section, View>>

function LibraryEmpty({
  context,
  section,
  noun,
}: {
  context: NonNullable<Props['context']>
  section: Section
  noun: string
}) {
  const { missing } = useSetup(context.request, context.user)
  if (missing('folders'))
    return (
      <>
        <p>Add a library folder so Hamster knows where your {noun} live.</p>
        <a className="empty-action" href="#/tools/media">
          Add a library folder
        </a>
      </>
    )
  return (
    <>
      <p>
        {noun[0].toUpperCase() + noun.slice(1)} you add or import from your folders appear here.
      </p>
      <a className="empty-action" href={'#/tools/discover/' + section}>
        Find {noun}
      </a>
    </>
  )
}

/** A row of choices that scrolls sideways on phones and keeps the chosen one in sight. */
function ChoiceRow({
  label,
  className,
  chosen,
  children,
}: {
  label: string
  className: string
  chosen?: string
  children: ReactNode
}) {
  const row = useRef<HTMLDivElement>(null)
  const { back, next } = useOverflow(row, children)
  useLayoutEffect(() => {
    const list = row.current!
    const button = list.querySelector<HTMLElement>('[aria-pressed=true]')
    if (!button) return
    const { left, right } = button.getBoundingClientRect()
    const box = list.getBoundingClientRect()
    // Leave part of the neighbour showing. scrollIntoView could also move the page.
    if (left < box.left) list.scrollLeft -= box.left - left + 32
    else if (right > box.right) list.scrollLeft += right - box.right + 32
  }, [chosen])
  return (
    <div
      ref={row}
      className={'choice-row subtabs ' + className}
      role="group"
      aria-label={label}
      data-back={back || undefined}
      data-next={next || undefined}
    >
      {children}
    </div>
  )
}

function Collection({
  movies: all,
  section,
  navigate,
  views,
  context,
  onItems,
}: Navigation & {
  movies: LibraryItem[]
  views: Views
  context?: Props['context']
  onItems: (items: LibraryItem[]) => void
}) {
  const phone = usePhone()
  const transfers = useTransfers(section, context)
  const watch = useWatchStates(section, context)
  const saved = views[section]
  const storageKey = 'library.view.' + section
  const [stored] = useState(() => savedView(preference(storageKey), Object.keys(groups)))
  const [query, setQuery] = useState(saved?.query ?? '')
  const [genre, setGenre] = useState(saved?.genre ?? '')
  const [kind, setKind] = useState(saved?.kind)
  const kinds = useMemo(() => kindChoices(all), [all])
  const shown = activeKind(kinds, kind)
  const movies = useMemo(
    () => (shown ? all.filter((item) => (item.kind ?? shown) === shown) : all),
    [all, shown]
  )
  const [filters, setFilters] = useState<Filters>(saved?.filters ?? stored.filters)
  const [expanded, setExpanded] = useState(false)
  const fields = useMemo(() => filterFields(section, movies, filters), [section, movies, filters])
  const [group, setGroup] = useState(
    () =>
      ((saved?.group === 'Downloading' ? undefined : saved?.group) ??
        stored.group ??
        defaultGroup(section, all)) as Group
  )
  function remember(choice: { group?: string; filters?: Filters }) {
    preference(storageKey, chosenView(preference(storageKey), Object.keys(groups), choice))
  }
  const [files, setFiles] = useState(
    () => section === 'books' && preference('library.books') === 'files'
  )
  const {
    sort,
    options: sortNames,
    change,
    error: sortError,
  } = useSort(files ? 'books-files' : viewNames[section], context)
  const [view, setView] = useState(
    () => layouts.find(({ id }) => id === preference('view'))?.id ?? 'grid'
  )
  const [limit, setLimit] = useState(saved?.limit ?? 60)
  const { label, icon: Icon } = sections[section]
  const noun =
    section === 'tvshows' ? 'TV shows' : (shown ? kindLabels[shown] : label).toLowerCase()
  const creator = isCreator(section)
  useLayoutEffect(() => {
    window.scrollTo(0, views[section]?.scroll ?? 0)
    return () => {
      if (views[section]) views[section].scroll = window.scrollY
    }
  }, [section, views])
  useLayoutEffect(() => {
    views[section] = { query, genre, kind, filters, group, limit, scroll: window.scrollY }
  }, [section, views, query, genre, kind, filters, group, limit])
  const genres = useMemo(
    () => Array.from(new Set(movies.flatMap((m) => m.genres))).sort(),
    [movies]
  )
  const matches = useMemo(() => {
    const words = searchWords(query.trim()).split(/\s+/)
    return movies.filter((m) => {
      if ((files && !m.file) || (genre && !m.genres.includes(genre)) || !matchesFilters(m, filters))
        return false
      if (!query) return true
      const haystack = searchWords(
        [
          m.title,
          m.subtitle,
          m.creator?.title,
          m.seriesName,
          m.file?.path,
          m.file?.format,
          m.year,
          ...m.genres,
        ].join(' ')
      )
      return words.every((word) => haystack.includes(word))
    })
  }, [movies, genre, filters, query, files])
  const visible = useMemo(
    () =>
      sorted(
        matches.filter((movie) => groups[group](movie, transfers, watch)),
        sort,
        files
      ),
    [matches, group, sort, files, transfers, watch]
  )
  useLayoutEffect(() => onItems(visible), [visible, onItems])
  const manage = !!context?.writable && context.user.isAdmin
  const [selecting, setSelecting] = useState(false)
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set())
  const anchor = useRef<string>(undefined)
  const selectButton = useRef<HTMLButtonElement>(null)
  // A filter also hides titles from bulk actions, so nothing out of sight changes.
  const selected = useMemo(() => visible.filter((item) => picked.has(item.id)), [visible, picked])
  function endSelection() {
    setSelecting(false)
    setPicked(new Set())
    anchor.current = undefined
    selectButton.current?.focus({ preventScroll: true })
  }
  useEffect(() => {
    if (!selecting) return
    const escape = (event: KeyboardEvent) => {
      if (
        event.key === 'Escape' &&
        !event.defaultPrevented &&
        !document.querySelector('dialog[open], :popover-open') &&
        !(event.target instanceof HTMLElement && event.target.matches('input, select'))
      )
        endSelection()
    }
    window.addEventListener('keydown', escape)
    return () => window.removeEventListener('keydown', escape)
  }, [selecting])
  const tabs = useMemo(() => {
    const keys: Group[] = creator
      ? ['All', 'Monitored', 'Unmonitored']
      : ['All', 'Available', 'Missing', 'Requested']
    if (section === 'tvshows' || section === 'albums') keys.splice(2, 0, 'Partial')
    if (watch || group === 'Unwatched') keys.splice(keys.indexOf('Missing'), 0, 'Unwatched')
    if (transfers.size || group === 'Downloading') keys.push('Downloading')
    return keys.map((name) => ({
      name,
      count: matches.filter((movie) => groups[name](movie, transfers, watch)).length,
    }))
  }, [matches, section, creator, transfers, group, watch])
  function clearFilters() {
    setFilters({})
    setGroup('All')
    remember({ group: 'All', filters: {} })
    setGenre('')
    setQuery('')
    setLimit(60)
    // On phones this choice counts as a filter, so clearing has to drop it too.
    if (files && (phone || !movies.some((movie) => movie.file))) showFiles(false)
    focusFilters()
  }
  const filterButton = useRef<HTMLButtonElement>(null)
  // The pressed button is about to go, so keep the keyboard near it.
  function focusFilters() {
    filterButton.current?.focus({ preventScroll: true })
  }
  function changeFilters(next: Filters) {
    setFilters(next)
    remember({ filters: next })
    setLimit(60)
  }
  function changeGenre(next: string) {
    setLimit(60)
    setGenre(next)
  }
  function showFiles(next: boolean) {
    setFiles(next)
    preference('library.books', next ? 'files' : 'titles')
    setGroup('All')
    setLimit(60)
  }
  const active = activeFilters(fields, filters, changeFilters)
  // Wider screens show these two in the toolbar, where they speak for themselves.
  if (phone && genre)
    active.unshift({ key: 'genre', title: genre, remove: () => changeGenre('') })
  if (phone && files)
    active.unshift({ key: 'files', title: 'Files only', remove: () => showFiles(false) })
  const filesOnly = section === 'books' && (
    <button className="library-files" aria-pressed={files} onClick={() => showFiles(!files)}>
      {files ? 'Show all titles' : 'Files only'}
    </button>
  )
  const layoutToggle = (
    <div className="toggle" role="group" aria-label="Layout">
      {layouts.map(({ id, label, icon: Icon }) => (
        <button
          key={id}
          aria-label={label}
          title={label}
          aria-pressed={view === id}
          onClick={() => {
            setView(id)
            preference('view', id)
          }}
        >
          <Icon />
        </button>
      ))}
    </div>
  )
  const pick = <PickForMe items={visible} open={(id) => navigate(section, id)} />
  return (
    <div className="library-collection">
      <div className="toolbar">
        <div className="library-title">
          <Heading section={section} />
          {!phone && pick}
        </div>
        <LibraryFilter
          noun={noun}
          query={query}
          change={(value) => {
            setLimit(60)
            setQuery(value)
          }}
        />
        {!!movies.length && (
          <button
            ref={filterButton}
            className="library-refine"
            data-active={active.length > 0 || undefined}
            aria-expanded={expanded}
            aria-controls="library-refinements"
            onClick={() => setExpanded(!expanded)}
          >
            <SlidersHorizontal />
            Filters{active.length ? ' (' + active.length + ')' : ''}
          </button>
        )}
        {manage && !!movies.length && (
          <button
            ref={selectButton}
            className="library-select"
            aria-label="Select"
            title="Select several titles"
            aria-pressed={selecting}
            onClick={() => (selecting ? endSelection() : setSelecting(true))}
          >
            <SquareCheck />
            <span>Select</span>
          </button>
        )}
        {!phone && (
          <div className="controls">
            {filesOnly}
            {(genres.length > 0 || genre) && (
              <label className="select">
                <select
                  aria-label="Genre"
                  value={genre}
                  onChange={(e) => changeGenre(e.target.value)}
                >
                  <option value="">All genres</option>
                  {genres.map((name) => (
                    <option key={name}>{name}</option>
                  ))}
                </select>
                <ChevronDown />
              </label>
            )}
            <LibrarySort noun={noun} sort={sort} sortNames={sortNames} change={change} />
            {layoutToggle}
          </div>
        )}
      </div>
      {kinds.length > 0 && (
        <ChoiceRow className="library-kinds" label="Media type" chosen={shown}>
          {kinds.map((choice) => (
            <button
              key={choice.kind}
              aria-pressed={choice.kind === shown}
              onClick={() => {
                setKind(choice.kind)
                setFilters({})
                setGenre('')
                setGroup('All')
                setLimit(60)
              }}
            >
              {choice.label}
              <span>{choice.count}</span>
            </button>
          ))}
        </ChoiceRow>
      )}
      <LibraryRefinements
        fields={fields}
        filters={filters}
        active={active.map((filter) => ({
          ...filter,
          remove: () => {
            filter.remove()
            focusFilters()
          },
        }))}
        expanded={expanded}
        change={changeFilters}
        clear={visible.length ? clearFilters : undefined}
        before={
          phone && (
            <>
              <Choice
                label="Sort"
                name={'Sort ' + noun}
                value={sort}
                choices={sortNames.map((name) => [name, name])}
                change={change}
              />
              {(genres.length > 0 || genre) && (
                <Choice
                  label="Genre"
                  value={genre}
                  choices={[['', 'Any'], ...genres.map((name): [string, string] => [name, name])]}
                  change={changeGenre}
                />
              )}
            </>
          )
        }
        after={
          phone && (
            <div className="library-view">
              {layoutToggle}
              {filesOnly}
              {pick}
            </div>
          )
        }
      />
      {sortError && <p role="alert">{sortError}</p>}
      <ChoiceRow className="tabs" label="Filter library" chosen={group}>
        {tabs.map(({ name, count }) => (
          <button
            key={name}
            aria-pressed={group === name}
            onClick={() => {
              setLimit(60)
              setGroup(name)
              remember({ group: name })
            }}
          >
            {name === 'Monitored' ? 'Following' : name === 'Unmonitored' ? 'Not following' : name}
            <span>{count}</span>
          </button>
        ))}
      </ChoiceRow>
      <p className="sr" role="status">
        {visible.length} {noun}
      </p>
      {visible.length ? (
        <>
          <div
            data-section={section}
            data-selecting={selecting || undefined}
            className={view === 'compact' ? 'grid compact' : view}
          >
            {visible.slice(0, limit).map((movie) => (
              <LibraryCard
                key={movie.id}
                movie={movie}
                section={section}
                sort={sort}
                files={files}
                navigate={navigate}
                transfer={transfers.get(movie.id)}
                watch={watch?.get(movie.id)}
                picked={picked.has(movie.id)}
                pick={
                  selecting
                    ? (id, range) => {
                        const order = visible.slice(0, limit).map((item) => item.id)
                        const from = range ? anchor.current : undefined
                        setPicked((ids) => toggleRange(ids, order, id, from))
                        anchor.current = id
                      }
                    : undefined
                }
                context={context}
              />
            ))}
          </div>
          {limit < visible.length && (
            <button className="more" onClick={() => setLimit(limit + 60)}>
              Show more ({visible.length - limit} remaining)
            </button>
          )}
        </>
      ) : (
        <div className="empty">
          <Icon />
          <h2>{movies.length ? 'No matching ' + noun : 'No ' + noun + ' yet'}</h2>
          {movies.length ? (
            <button onClick={clearFilters}>Clear filters</button>
          ) : (
            context && <LibraryEmpty context={context} section={section} noun={noun} />
          )}
        </div>
      )}
      {selecting && manage && (
        <BulkBar
          context={context}
          section={section}
          selected={selected}
          total={visible.length}
          selectAll={() => setPicked(new Set([...picked, ...visible.map((item) => item.id)]))}
          clear={() => setPicked(new Set())}
          done={endSelection}
        />
      )}
    </div>
  )
}

export default function App({
  user,
  movies,
  login,
  logout,
  error,
  loading,
  refresh,
  detail,
  roots,
  scan,
  section,
  navigate,
  selectedId,
  checkSession,
  context,
  page,
  enabled,
  api,
  actions,
}: Props) {
  const [collapsed, setCollapsed] = useState(() => preference('sidebar') === 'collapsed')
  const drawer = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const wide = matchMedia('(min-width: 1001px)')
    const close = () => drawer.current?.close()
    wide.addEventListener('change', close)
    window.addEventListener('hashchange', close)
    return () => {
      wide.removeEventListener('change', close)
      window.removeEventListener('hashchange', close)
    }
  }, [])
  useLayoutEffect(() => {
    window.scrollTo(0, 0)
  }, [page, section])
  const library = useLastLibrary({ section, enabled, page })
  const reports = useOpenReports(context?.request, user)
  const [scanning, setScanning] = useState(false)
  const views = useRef<Views>({})
  const [items, setItems] = useState<LibraryItem[]>([])
  const index = selectedId ? items.findIndex((item) => item.id === selectedId) : -1
  const selected = selectedId ? movies?.find((m) => m.id === selectedId) : undefined
  const [failure, setFailure] = useState('')
  useEffect(() => {
    setScanning(false)
    setFailure('')
  }, [user?.id, section, selectedId])
  const loadFailure = useLoadFailure(section, error, loading, refresh)
  const refused = loadFailure?.error instanceof ApiError && loadFailure.error.status === 403
  if (!user) return <Login login={login} error={error} />
  const noun = section === 'tvshows' ? 'TV shows' : sections[section].label.toLowerCase()
  function openNavigation() {
    const panel = drawer.current!
    panel.showModal()
    const nav = panel.querySelector('nav')!
    nav.scrollTop = 0
    nav.querySelector('[aria-current]')?.scrollIntoView({ block: 'nearest' })
  }
  const navigation = (
    <LibraryNav
      library={library}
      user={user}
      reports={reports}
      page={page}
      close={() => drawer.current?.close()}
      logout={() => logout().catch((err) => setFailure(message(err)))}
    />
  )
  return (
    <Playback
      userId={user.id}
      sync={context?.writable ? context.request : undefined}
      checkSession={checkSession}
      closeDetails={selectedId ? () => navigate(section) : undefined}
    >
      <div className="shell" data-collapsed={collapsed}>
        <aside className="sidebar desktop-sidebar">{navigation}</aside>
        <dialog
          className="sidebar nav-drawer"
          ref={drawer}
          aria-label="Navigation"
          onClick={(event) => {
            const { left, right } = event.currentTarget.getBoundingClientRect()
            if (
              event.target === event.currentTarget &&
              (event.clientX < left || event.clientX >= right)
            )
              drawer.current?.close()
          }}
        >
          {navigation}
        </dialog>
        <div className="content-pane">
          <header>
            <div className="wrap">
              <button
                className="icon drawer-toggle"
                aria-label="Open navigation"
                aria-haspopup="dialog"
                onClick={openNavigation}
              >
                <Menu />
              </button>
              <button
                className="icon desktop-toggle"
                aria-label={collapsed ? 'Show sidebar' : 'Hide sidebar'}
                aria-expanded={!collapsed}
                onClick={() => {
                  preference('sidebar', collapsed ? 'expanded' : 'collapsed')
                  setCollapsed(!collapsed)
                }}
              >
                <PanelLeft />
              </button>
              <span className="page-title">
                {page && page !== 'Tracks' ? titleFor(page) : 'Library'}
              </span>
              <div className="actions">
                <small className="mode">
                  {!context?.writable
                    ? 'Read only'
                    : context.jobs
                      ? 'Monitoring on'
                      : 'Manual mode'}
                </small>
                {context && page !== 'Settings' && (
                  <SettingsFinder context={context} variant="header" />
                )}
                {context && page !== 'Activity' && (
                  <DownloadIndicator key={page ?? section} context={context} />
                )}
                {!page && section === 'movies' && user.isAdmin && (
                  <button
                    className="scan-preview"
                    aria-label="Scan preview"
                    title="Scan preview"
                    onClick={() => setScanning(true)}
                  >
                    <FolderSearch />
                    Scan preview
                  </button>
                )}
                {(!page || page === 'Tracks') && (
                  <button
                    className="icon"
                    title="Refresh library"
                    aria-label="Refresh library"
                    onClick={page === 'Tracks' ? context?.refresh : refresh}
                  >
                    <RefreshCw />
                  </button>
                )}
                {user.isAdmin && (!page || page === 'Tracks' || page === 'Missing') && (
                  <a
                    className="library-add"
                    href={'#/tools/discover/' + (page === 'Tracks' ? 'tracks' : section)}
                  >
                    <Plus />
                    Add
                  </a>
                )}
              </div>
            </div>
          </header>
          <main className="wrap">
            {failure && <p role="alert">{failure}</p>}
            {(!page || page === 'Missing' || page === 'Tracks') && (
              <LibraryTabs section={section} enabled={enabled} page={page} />
            )}
            {page === 'Tracks' && context ? (
              <Tracks
                request={context.request}
                writable={context.writable}
                user={user}
                open={navigate}
              />
            ) : page && context ? (
              <ToolPage key={page} page={page} context={context} />
            ) : loadFailure && !movies?.length ? (
              // An earlier empty answer proves nothing now, so do not call the library empty.
              <div className="library-collection">
                <div className="toolbar">
                  <Heading section={section} />
                </div>
                <LoadFailure noun={noun} {...loadFailure} />
              </div>
            ) : movies ? (
              <>
                {loadFailure && <LoadFailure noun={noun} stale {...loadFailure} />}
                <Collection
                  key={section}
                  movies={movies}
                  section={section}
                  navigate={navigate}
                  views={views.current}
                  onItems={setItems}
                  context={context}
                />
              </>
            ) : (
              <p role="status">Loading library…</p>
            )}
          </main>
        </div>
      </div>
      <TabBar page={page} library={library} context={context} more={openNavigation} />
      {!page && scanning && section === 'movies' && user.isAdmin && (
        <Sheet title="Scan preview" close={() => setScanning(false)}>
          <Scan roots={roots} scan={scan} />
        </Sheet>
      )}
      {selectedId && (
        <Sheet
          key={section}
          pager={
            index < 0 || !movies
              ? undefined
              : {
                  index,
                  total: items.length,
                  go: (next) =>
                    location.replace('#/' + section + '/' + encodeURIComponent(items[next].id)),
                }
          }
          title={detailTitle(section, selected, sections[section].singular)}
          finder
          close={() => navigate(section)}
        >
          <Details
            // A refusal of the library also reloads open details instead of keeping them.
            key={selectedId + refused}
            request={api}
            context={context}
            id={selectedId}
            movie={selected}
            detail={detail}
            actions={actions}
            section={section}
            navigate={navigate}
            reading={section === 'books' && location.hash.endsWith('?read')}
          />
        </Sheet>
      )}
    </Playback>
  )
}
