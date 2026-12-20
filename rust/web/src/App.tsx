import { sorted, views as viewNames } from './sort'
import { useQuery } from '@tanstack/react-query'
import { StreamingBadges } from './StreamingBadges'
import { CatalogCover } from './CatalogCover'
import { useSort } from './useSort'
import { Fragment, useLayoutEffect, useEffect, useMemo, useRef, useState } from 'react'
import {
  ChevronsUpDown,
  LibraryBig,
  ArrowLeft,
  Plus,
  ArrowDownWideNarrow,
  CheckCircle2,
  ChevronDown,
  CircleDashed,
  BookOpen,
  UserRound,
  Disc3,
  MicVocal,
  Tv,
  ChevronRight,
  CircleDot,
  Film,
  FolderSearch,
  LayoutGrid,
  List,
  LogOut,
  PanelLeft,
  Menu,
  Monitor,
  Moon,
  RefreshCw,
  Search,
  Star,
  Sun,
  X,
} from 'lucide-react'
import { HamsterIcon } from './HamsterIcon'
import type { LibraryItem, ItemDetail, Props, ScanPreview, Section } from './types'
import './app.css'
import './library.css'
import { Sheet } from './Sheet'
import Episodes from './Episodes'
import { DetailHero } from './DetailHero'
import SimilarTitles from './Related'
import { settingsArea, settingsGroups, titleFor } from './Settings'
import { ToolPage } from './Tools'
import { pages, toolSlug, type Page } from './navigation'
import './sidebar.css'
import './tabs.css'
import { Playback, MediaActions } from './Player'

const sections = {
  movies: { label: 'Movies', singular: 'Movie', icon: Film },
  tvshows: { label: 'TV shows', singular: 'TV show', icon: Tv },
  albums: { label: 'Albums', singular: 'Album', icon: Disc3 },
  artists: { label: 'Artists', singular: 'Artist', icon: MicVocal },
  books: { label: 'Books', singular: 'Book', icon: BookOpen },
  authors: { label: 'Authors', singular: 'Author', icon: UserRound },
}

type Navigation = Pick<Props, 'section' | 'navigate'>

function isCreator(section: Section) {
  return section === 'authors' || section === 'artists'
}

function LibraryNav({
  section,
  enabled,
  user,
  page,
  close,
  logout,
}: Pick<Props, 'section' | 'enabled' | 'page'> & {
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
  const first = enabled?.find((s) => s !== 'authors' && s !== 'artists') ?? 'movies'
  const library = useRef('#/' + first)
  useLayoutEffect(() => {
    if (!page) library.current = '#/' + section
    if (page === 'Tracks') library.current = '#/albums'
  }, [page, section])
  const [menu, setMenu] = useState(false)
  const footer = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!menu) return
    function dismiss(event: Event) {
      if (!footer.current?.contains(event.target as Node)) setMenu(false)
    }
    function escape(event: KeyboardEvent) {
      if (event.key === 'Escape') {
        event.preventDefault()
        setMenu(false)
        footer.current?.querySelector('button')?.focus()
      }
    }
    document.addEventListener('pointerdown', dismiss)
    document.addEventListener('focusin', dismiss)
    document.addEventListener('keydown', escape)
    return () => {
      document.removeEventListener('pointerdown', dismiss)
      document.removeEventListener('focusin', dismiss)
      document.removeEventListener('keydown', escape)
    }
  }, [menu])
  function link(key: Page, active = page === key, label = titleFor(key)) {
    const Icon = pages[key]
    return (
      <a
        key={key}
        href={'#/tools/' + toolSlug(key)}
        title={label}
        aria-current={active ? 'page' : undefined}
        onClick={close}
      >
        <Icon />
        <span>{label}</span>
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
            href={
              enabled?.includes(library.current.slice(2) as Section)
                ? library.current
                : '#/' + first
            }
            onClick={close}
            aria-current={!page || page === 'Tracks' || page === 'Missing' ? 'page' : undefined}
          >
            <LibraryBig />
            Library
          </a>
          {link('Watchlist')}
          {link('Calendar')}
          {link('Discover', page === 'Discover' || page === 'Releases')}
          {link('Activity', page === 'Activity' || page === 'Review' || page === 'Imports')}
          {user.isAdmin && <div className="nav-settings">{link('Settings')}</div>}
        </nav>
      )}
      <div className="sidebar-foot" ref={footer}>
        <button
          className="account-trigger"
          aria-expanded={menu}
          onClick={() => setMenu(!menu)}
          aria-label="User menu"
        >
          <span className="avatar">{(user.fullName || user.email).slice(0, 1).toUpperCase()}</span>
          <span>
            {user.fullName || user.email}
            <small>{user.fullName ? user.email : user.isAdmin ? 'Administrator' : 'Member'}</small>
          </span>
          <ChevronsUpDown />
        </button>
        {menu && (
          <div className="account-popover">
            <a
              href="#/tools/account"
              onClick={() => {
                setMenu(false)
                close()
              }}
            >
              <UserRound />
              Profile
            </a>
            <Theme choices />
            <button
              onClick={() => {
                setMenu(false)
                close()
                logout()
              }}
            >
              <LogOut />
              Sign out
            </button>
          </div>
        )}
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

function Heading({ section, navigate }: Navigation) {
  const choices: Section[] =
    section === 'albums' || section === 'artists'
      ? ['albums', 'artists']
      : section === 'books' || section === 'authors'
        ? ['books', 'authors']
        : [section]
  return (
    <div className={choices.length > 1 ? 'heading subtabs' : 'heading'}>
      {choices.map((key) =>
        key === section ? (
          <h1 key={key}>{sections[key].label}</h1>
        ) : (
          <button key={key} onClick={() => navigate(key)}>
            {sections[key].label}
          </button>
        )
      )}
      {section === 'albums' || section === 'artists' ? <a href="#/tools/tracks">Tracks</a> : null}
    </div>
  )
}

// Preferences are optional in browsers that block storage on LAN addresses.
function preference(key: string, value?: string) {
  try {
    if (value !== undefined) localStorage.setItem(key, value)
    return localStorage.getItem(key)
  } catch {
    return null
  }
}

function message(error: unknown) {
  return error instanceof Error ? error.message : 'Something went wrong. Please try again.'
}

function Brand() {
  return (
    <strong className="brand">
      <HamsterIcon />
      Hamster
    </strong>
  )
}

function Theme({ choices = false }: { choices?: boolean }) {
  const modes = ['system', 'light', 'dark']
  const [mode, setMode] = useState(() => preference('theme') || modes[0])
  useEffect(() => {
    document.documentElement.dataset.theme = mode
    preference('theme', mode)
  }, [mode])
  useEffect(() => {
    function sync() {
      setMode(preference('theme') || 'system')
    }
    window.addEventListener('hamster-theme', sync)
    return () => window.removeEventListener('hamster-theme', sync)
  }, [])
  function choose(value: string) {
    preference('theme', value)
    setMode(value)
    window.dispatchEvent(new Event('hamster-theme'))
  }
  if (choices)
    return (
      <div className="theme-choices" role="group" aria-label="Theme">
        {modes.map((value, i) => {
          const Icon = [Monitor, Sun, Moon][i]
          return (
            <button key={value} aria-pressed={value === mode} onClick={() => choose(value)}>
              <Icon />
              {value}
            </button>
          )
        })}
      </div>
    )
  const Icon = mode === 'system' ? Monitor : mode === 'dark' ? Moon : Sun
  const next = modes[(modes.indexOf(mode) + 1) % modes.length]
  const label = 'Theme: ' + mode + '. Switch to ' + next
  return (
    <button aria-label={label} title={label} className="icon" onClick={() => choose(next)}>
      <Icon />
    </button>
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
          <Theme />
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
        {(failure || error) && <p role="alert">{failure || error}</p>}
        <button className="primary" disabled={busy}>
          {busy ? 'Signing in…' : 'Sign in'}
        </button>
      </form>
    </main>
  )
}

function Poster({ movie, section }: { movie: LibraryItem; section: Section }) {
  const Icon = sections[section].icon
  const [failed, setFailed] = useState('')
  return (
    <span className="poster" data-art={section} aria-hidden="true">
      {movie.posterUrl && movie.posterUrl !== failed ? (
        <img
          alt=""
          src={movie.posterUrl}
          loading="lazy"
          decoding="async"
          referrerPolicy="no-referrer"
          onLoad={(e) => {
            if (e.currentTarget.naturalWidth <= 2) setFailed(movie.posterUrl!)
          }}
          onError={() => setFailed(movie.posterUrl!)}
        />
      ) : (
        <>
          <Icon />
          <span>{movie.title}</span>
        </>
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

function Availability({ movie }: { movie: LibraryItem }) {
  const label = movie.partial
    ? 'Partial'
    : movie.hasFile
      ? 'Available'
      : movie.requested
        ? 'Requested'
        : 'Missing'
  const Icon = movie.partial ? CircleDot : movie.hasFile ? CheckCircle2 : CircleDashed
  return (
    <span
      className={
        'availability ' + (movie.partial ? 'partial' : movie.hasFile ? 'complete' : 'missing')
      }
      title={label}
    >
      <Icon />
      <span>{label}</span>
    </span>
  )
}

function searchWords(value: string) {
  return value.toLowerCase().normalize('NFKD').replace(/\p{M}/gu, '').replace(/ß/g, 'ss')
}

function Related({ item, navigate, section }: Navigation & { item: ItemDetail }) {
  const [group, setGroup] = useState('')
  const [query, setQuery] = useState('')
  const [available, setAvailable] = useState(false)
  const [limit, setLimit] = useState(40)
  const all = item.rows ?? []
  if (!all.length) return null
  const groups = [...new Set(all.map((row) => row.group).filter(Boolean))]
  const words = searchWords(query.trim()).split(/\s+/)
  const matches = all.filter((row) => {
    if ((group && row.group !== group) || (available && !row.available)) return false
    if (!query) return true
    const haystack = searchWords([row.title, row.meta, row.group].join(' '))
    return words.every((word) => haystack.includes(word))
  })
  const title = section === 'albums' ? 'Tracks' : section === 'artists' ? 'Albums' : 'Books'
  return (
    <section className="work-list" aria-label={title}>
      <div className="work-heading">
        <h2>
          {title}{' '}
          <small>
            {matches.length === all.length ? all.length : matches.length + ' of ' + all.length}
          </small>
        </h2>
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
      {!matches.length && <p>No matching {title.toLowerCase()}.</p>}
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
            <li key={target?.id ?? row.group + '-' + row.title + '-' + index}>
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
  writable,
  admin,
  section,
  navigate,
}: Navigation & {
  admin: boolean
  writable?: boolean
  id: string
  movie?: LibraryItem
  request?: Props['api']
  detail: Props['detail']
  actions?: Props['actions']
}) {
  const [item, setItem] = useState<ItemDetail>()
  const [error, setError] = useState('')
  const [attempt, retry] = useState(0)
  useEffect(() => {
    let active = true
    setError('')
    detail(id)
      .then((result) => {
        if (active) setItem(result)
      })
      .catch((err) => {
        if (active) setError(message(err))
      })
    return () => {
      active = false
    }
  }, [detail, id, attempt])
  const data = item ?? movie
  if (!data)
    return error ? (
      <p role="alert">
        {error} <button onClick={() => retry(attempt + 1)}>Retry</button>
      </p>
    ) : (
      <p role="status">Loading details…</p>
    )
  const file = item?.movieFile
  const creator = data.creator
  const facts = [...(item?.facts ?? [])]
  if (isCreator(section) || section === 'movies' || section === 'tvshows')
    facts.push({ label: 'Monitored', value: data.monitored ? 'Yes' : 'No' })
  if (!isCreator(section)) facts.push({ label: 'Requested', value: data.requested ? 'Yes' : 'No' })
  if (data.addedAt)
    facts.push({ label: 'Added', value: new Date(data.addedAt).toLocaleDateString() })
  return (
    <>
      <DetailHero
        section={section}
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
        status={!isCreator(section) && <Availability movie={data} />}
        rating={data.rating}
        genres={data.genres}
        overview={data.overview}
        request={request}
        tmdbId={data.tmdbId}
        contents={
          item &&
          (section === 'tvshows' ? (
            <Episodes item={item} />
          ) : (
            <Related item={item} section={section} navigate={navigate} />
          ))
        }
      >
        {item && (
          <div className="detail-controls">
            <MediaActions item={item} />
            {actions?.(item, section)}
          </div>
        )}
      </DetailHero>
      <dl className="library-facts">
        {facts.map(({ label, value }) => (
          <div key={label} className={label === 'File' ? 'library-path' : undefined}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
        {file && (
          <>
            <div className="library-path">
              <dt>File</dt>
              <dd>{file.path}</dd>
            </div>
            {file.size != null && (
              <div>
                <dt>Size</dt>
                <dd>{(Number(file.size) / 1024 ** 3).toFixed(2)} GiB</dd>
              </div>
            )}
            {file.summary && (
              <div>
                <dt>Quality</dt>
                <dd>{file.summary}</dd>
              </div>
            )}
          </>
        )}
      </dl>
      {request && item?.tmdbId && (section === 'movies' || section === 'tvshows') && (
        <SimilarTitles
          admin={admin}
          request={request}
          writable={!!writable}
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
type Transfer = { progress: number; status: string } & Partial<
  Record<(typeof queueFields)[keyof typeof queueFields], string>
>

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
        const id = entry[queueFields[section]]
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
    const date = Date.parse((imported ? movie.fileAddedAt : movie.addedAt) ?? '')
    if (Number.isFinite(date))
      return (imported ? 'Imported ' : 'Added ') + new Date(date).toLocaleDateString()
  }
}

function LibraryCard({
  movie,
  section,
  sort,
  files,
  navigate,
  transfer,
  request,
}: Navigation & {
  movie: LibraryItem
  sort: string
  files: boolean
  transfer?: Transfer
  request: Props['api']
}) {
  const creator = isCreator(section)
  const subtitle = creator
    ? movie.progress
    : [
        movie.subtitle,
        movie.year,
        duration(movie.runtime),
        movie.seasonCount
          ? movie.seasonCount + ' season' + (movie.seasonCount === 1 ? '' : 's')
          : null,
      ]
        .filter(Boolean)
        .join(' · ')
  const extra = sortDetail(movie, sort, files)
  return (
    <button className="movie" onClick={() => navigate(section, movie.id)}>
      <Poster movie={movie} section={section} />
      <span className="library-caption">
        <strong title={movie.title}>{movie.title}</strong>
        <span className="library-subtitle">{subtitle || '—'}</span>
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
        {movie.progress && !creator && <span>{movie.progress}</span>}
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
  )
}

const groups = {
  All: () => true,
  Downloading: (movie: LibraryItem, transfers: Map<string, Transfer>) => transfers.has(movie.id),
  Available: (movie: LibraryItem) => movie.hasFile && !movie.partial,
  Partial: (movie: LibraryItem) => !!movie.partial,
  Missing: (movie: LibraryItem) => !movie.hasFile && !movie.partial,
  Monitored: (movie: LibraryItem) => movie.monitored,
  Unmonitored: (movie: LibraryItem) => !movie.monitored,
  Requested: (movie: LibraryItem) => movie.requested,
}

type View = {
  query: string
  genre: string
  group: keyof typeof groups
  limit: number
  scroll: number
}
type Views = Partial<Record<Section, View>>

function Collection({
  movies,
  section,
  navigate,
  views,
  context,
}: Navigation & { movies: LibraryItem[]; views: Views; context?: Props['context'] }) {
  const transfers = useTransfers(section, context)
  const saved = views[section]
  const [query, setQuery] = useState(saved?.query ?? '')
  const [genre, setGenre] = useState(saved?.genre ?? '')
  const [group, setGroup] = useState<keyof typeof groups>(saved?.group ?? 'All')
  const [files, setFiles] = useState(
    () => section === 'books' && preference('library.books') === 'files'
  )
  const {
    sort,
    options: sortNames,
    change,
    error: sortError,
  } = useSort(files ? 'books-files' : viewNames[section], context)
  const [list, setList] = useState(() => preference('view') === 'list')
  const [limit, setLimit] = useState(saved?.limit ?? 60)
  const { label, icon: Icon } = sections[section]
  const noun = section === 'tvshows' ? 'TV shows' : label.toLowerCase()
  const creator = isCreator(section)
  useLayoutEffect(() => {
    window.scrollTo(0, views[section]?.scroll ?? 0)
    return () => {
      if (views[section]) views[section].scroll = window.scrollY
    }
  }, [section, views])
  useLayoutEffect(() => {
    views[section] = { query, genre, group, limit, scroll: window.scrollY }
  }, [section, views, query, genre, group, limit])
  const search = useRef<HTMLInputElement>(null)
  useEffect(() => {
    const focusSearch = (event: KeyboardEvent) => {
      if (
        event.key === '/' &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.altKey &&
        !document.querySelector('dialog[open]') &&
        event.target !== search.current
      ) {
        event.preventDefault()
        search.current?.focus()
      }
    }
    window.addEventListener('keydown', focusSearch)
    return () => window.removeEventListener('keydown', focusSearch)
  }, [])
  const genres = useMemo(
    () => Array.from(new Set(movies.flatMap((m) => m.genres))).sort(),
    [movies]
  )
  const matches = useMemo(() => {
    const words = searchWords(query.trim()).split(/\s+/)
    return movies.filter((m) => {
      if ((files && !m.file) || (genre && !m.genres.includes(genre))) return false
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
  }, [movies, genre, query, files])
  const visible = useMemo(
    () =>
      sorted(
        matches.filter((movie) => groups[group](movie, transfers)),
        sort,
        files
      ),
    [matches, group, sort, files, transfers]
  )
  const tabs = useMemo(() => {
    const keys: Array<keyof typeof groups> = creator
      ? ['All', 'Monitored', 'Unmonitored']
      : ['All', 'Available', 'Missing', 'Requested']
    if (section === 'tvshows' || section === 'albums') keys.splice(2, 0, 'Partial')
    if (transfers.size || group === 'Downloading') keys.push('Downloading')
    return keys.map((name) => ({
      name,
      count: matches.filter((movie) => groups[name](movie, transfers)).length,
    }))
  }, [matches, section, creator, transfers, group])
  function chooseView(value: boolean) {
    setList(value)
    preference('view', value ? 'list' : 'grid')
  }
  return (
    <div className="library-collection">
      <div className="toolbar">
        <Heading section={section} navigate={navigate} />
        <label className="search">
          <Search />
          <input
            ref={search}
            type="search"
            aria-label={'Search ' + noun}
            placeholder={'Search ' + noun}
            value={query}
            onChange={(e) => {
              setLimit(60)
              setQuery(e.target.value)
            }}
          />
          {!query && <kbd>/</kbd>}
        </label>
        <div className="controls">
          {section === 'books' && (
            <button
              className="library-files"
              aria-pressed={files}
              onClick={() => {
                setFiles(!files)
                preference('library.books', files ? 'titles' : 'files')
                setGroup('All')
                setLimit(60)
              }}
            >
              {files ? 'Show all titles' : 'Files only'}
            </button>
          )}
          {(genres.length > 0 || genre) && (
            <label className="select">
              <select
                aria-label="Genre"
                value={genre}
                onChange={(e) => {
                  setLimit(60)
                  setGenre(e.target.value)
                }}
              >
                <option value="">All genres</option>
                {genres.map((name) => (
                  <option key={name}>{name}</option>
                ))}
              </select>
              <ChevronDown />
            </label>
          )}
          <label className="select sort">
            <ArrowDownWideNarrow />
            <select
              aria-label={'Sort ' + noun}
              value={sort}
              onChange={(e) => change(e.target.value)}
            >
              {sortNames.map((name) => (
                <option key={name} value={name}>
                  {name}
                </option>
              ))}
            </select>
            <ChevronDown />
          </label>
          <div className="toggle">
            <button
              aria-label="Poster grid"
              title="Poster grid"
              aria-pressed={!list}
              onClick={() => chooseView(false)}
            >
              <LayoutGrid />
            </button>
            <button
              aria-label="List view"
              title="List view"
              aria-pressed={list}
              onClick={() => chooseView(true)}
            >
              <List />
            </button>
          </div>
        </div>
      </div>
      {sortError && <p role="alert">{sortError}</p>}
      <div className="tabs subtabs" role="group" aria-label="Filter library">
        {tabs.map(({ name, count }) => (
          <button
            key={name}
            aria-pressed={group === name}
            onClick={() => {
              setLimit(60)
              setGroup(name)
            }}
          >
            {name}
            <span>{count}</span>
          </button>
        ))}
      </div>
      <p className="sr" role="status">
        {visible.length} {noun}
      </p>
      {visible.length ? (
        <>
          <div data-section={section} className={list ? 'list' : 'grid'}>
            {visible.slice(0, limit).map((movie) => (
              <LibraryCard
                key={movie.id}
                movie={movie}
                section={section}
                sort={sort}
                files={files}
                navigate={navigate}
                transfer={transfers.get(movie.id)}
                request={context?.request}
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
            <button
              onClick={() => {
                setGroup('All')
                setGenre('')
                setQuery('')
                if (files && !movies.some((movie) => movie.file)) {
                  setFiles(false)
                  preference('library.books', 'titles')
                }
              }}
            >
              Clear filters
            </button>
          ) : (
            <p>Add {noun} in Hamster, then refresh this library.</p>
          )}
        </div>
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
  const [scanning, setScanning] = useState(false)
  const views = useRef<Views>({})
  const selected = selectedId ? movies?.find((m) => m.id === selectedId) : undefined
  const [failure, setFailure] = useState('')
  useEffect(() => {
    setScanning(false)
    setFailure('')
  }, [user?.id, section, selectedId])
  if (!user) return <Login login={login} error={error} />
  const navigation = (
    <LibraryNav
      enabled={enabled}
      section={section}
      user={user}
      page={page}
      close={() => drawer.current?.close()}
      logout={() => logout().catch((err) => setFailure(message(err)))}
    />
  )
  return (
    <Playback
      userId={user.id}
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
            if (
              event.target === event.currentTarget &&
              event.clientX >= event.currentTarget.getBoundingClientRect().right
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
                onClick={() => {
                  const panel = drawer.current!
                  panel.showModal()
                  const nav = panel.querySelector('nav')!
                  nav.scrollTop = 0
                  nav.querySelector('[aria-current]')?.scrollIntoView({ block: 'nearest' })
                }}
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
              <span className="page-title">{page ? titleFor(page) : 'Library'}</span>
              <div className="actions">
                <small className="mode">
                  {!context?.writable
                    ? 'Read only'
                    : context.jobs
                      ? 'Monitoring on'
                      : 'Manual mode'}
                </small>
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
                {!page && (
                  <button
                    className="icon"
                    title="Refresh library"
                    aria-label="Refresh library"
                    onClick={refresh}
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
                    {page === 'Tracks' ? 'Find song' : 'Add'}
                  </a>
                )}
                <Theme />
              </div>
            </div>
          </header>
          <main className="wrap">
            {failure && <p role="alert">{failure}</p>}
            {error && (
              <p role="alert">
                {error} <button onClick={refresh}>Retry</button>
              </p>
            )}
            {(!page || page === 'Missing' || page === 'Tracks') && (
              <LibraryTabs section={section} enabled={enabled} page={page} />
            )}
            {page === 'Tracks' && (
              <div className="heading tracks-heading subtabs">
                <a href="#/albums">Albums</a>
                <a href="#/artists">Artists</a>
                <h1>Tracks</h1>
              </div>
            )}
            {page && context ? (
              <ToolPage key={page} page={page} context={context} />
            ) : movies ? (
              <Collection
                key={section}
                movies={movies}
                section={section}
                navigate={navigate}
                views={views.current}
                context={context}
              />
            ) : (
              !error && <p role="status">Loading library…</p>
            )}
          </main>
        </div>
      </div>
      {!page && scanning && section === 'movies' && user.isAdmin && (
        <Sheet title="Scan preview" close={() => setScanning(false)}>
          <Scan roots={roots} scan={scan} />
        </Sheet>
      )}
      {selectedId && (
        <Sheet
          key={section + selectedId}
          title={sections[section].singular + ' details'}
          close={() => navigate(section)}
        >
          <Details
            request={api}
            admin={user.isAdmin}
            writable={context?.writable}
            id={selectedId}
            movie={selected}
            detail={detail}
            actions={actions}
            section={section}
            navigate={navigate}
          />
        </Sheet>
      )}
    </Playback>
  )
}
