import { useQuery } from '@tanstack/react-query'
import {
  Fragment,
  useLayoutEffect,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import {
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
import { groups as toolGroups, pages, toolSlug, ToolPage, type Page } from './Tools'
import './sidebar.css'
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
  const active = section === 'artists' ? 'albums' : section === 'authors' ? 'books' : section
  function link(key: Page) {
    const Icon = pages[key]
    return (
      <a
        key={key}
        href={'#/tools/' + toolSlug(key)}
        aria-current={page === key ? 'page' : undefined}
        onClick={close}
      >
        <Icon />
        {key}
      </a>
    )
  }
  return (
    <>
      <div className="sidebar-top">
        <Brand />
        <button className="icon drawer-close" aria-label="Close navigation" onClick={close}>
          <X />
        </button>
      </div>
      <nav aria-label="Library">
        {link('Overview')}
        {link('For you')}
        {link('Watchlist')}
        {link('Calendar')}
        {link('Activity')}
        <h2>Library</h2>
        {(['movies', 'tvshows', 'albums', 'books'] as const)
          .filter((key) => !enabled || enabled.includes(key))
          .map((key) => {
            const { label, icon: Icon } = sections[key]
            return (
              <a
                key={key}
                href={'#/' + key}
                onClick={close}
                aria-current={!page && active === key ? 'page' : undefined}
              >
                <Icon />
                {key === 'albums' ? 'Music' : label}
              </a>
            )
          })}
        {(!enabled || enabled.includes('albums')) && link('Tracks')}
        {user.isAdmin && (
          <>
            <h2>Manage</h2>
            {toolGroups.Manage.map(link)}
            <details open={!!page && toolGroups.Server.includes(page)}>
              <summary>
                <Monitor />
                Server
                <ChevronDown />
              </summary>
              {toolGroups.Server.map(link)}
            </details>
          </>
        )}
      </nav>
      <div className="sidebar-foot">
        <a
          aria-label="Account"
          title={user.email}
          href="#/tools/account"
          onClick={close}
          aria-current={page === 'Account' ? 'page' : undefined}
        >
          <span className="avatar">{(user.fullName || user.email).slice(0, 1).toUpperCase()}</span>
          <span>
            {user.fullName || user.email}
            <small>Account</small>
          </span>
        </a>
        <button
          className="icon"
          aria-label={'Sign out ' + user.email}
          title="Sign out"
          onClick={logout}
        >
          <LogOut />
        </button>
      </div>
    </>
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
    <div className="heading">
      {choices.map((key) =>
        key === section ? (
          <h1 key={key}>{sections[key].label}</h1>
        ) : (
          <button key={key} onClick={() => navigate(key)}>
            {sections[key].label}
          </button>
        )
      )}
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

function Theme() {
  const modes = ['system', 'light', 'dark']
  const [mode, setMode] = useState(() => preference('theme') || modes[0])
  useEffect(() => {
    document.documentElement.dataset.theme = mode
    preference('theme', mode)
  }, [mode])
  const Icon = mode === 'system' ? Monitor : mode === 'dark' ? Moon : Sun
  const next = modes[(modes.indexOf(mode) + 1) % modes.length]
  const label = 'Theme: ' + mode + '. Switch to ' + next
  return (
    <button aria-label={label} title={label} className="icon" onClick={() => setMode(next)}>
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

function Sheet({
  title,
  children,
  close,
}: {
  title: string
  children: ReactNode
  close: () => void
}) {
  const dialog = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])
  return (
    <dialog
      ref={dialog}
      aria-labelledby="sheet-title"
      onCancel={(e) => {
        if (e.target === e.currentTarget) close()
      }}
      onClick={(e) => {
        if (
          e.target === e.currentTarget &&
          e.clientX < e.currentTarget.getBoundingClientRect().left
        )
          close()
      }}
    >
      <div className="sheet-head line">
        <h2 id="sheet-title">{title}</h2>
        <button className="icon" aria-label="Close" onClick={close}>
          <X />
        </button>
      </div>
      <div className="sheet-body">{children}</div>
    </dialog>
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
  const label = movie.partial ? 'Partial' : movie.hasFile ? 'Available' : 'Missing'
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

function Related({ item, navigate }: { item: ItemDetail; navigate: Props['navigate'] }) {
  if (!item.rows?.length) return null
  return (
    <ul className="related">
      {item.rows.map((row, index) => {
        const target = row.target
        const content = (
          <>
            {row.available !== undefined && (
              <span
                className={row.available ? 'complete' : 'missing'}
                role="img"
                aria-label={row.available ? 'Available' : 'Missing'}
              >
                {row.available ? <CheckCircle2 /> : <CircleDashed />}
              </span>
            )}
            <span>{row.title}</span>
            {row.meta && <small>{row.meta}</small>}
            {target && <ChevronRight />}
            {!target && <MediaActions item={item} row={row} />}
          </>
        )
        return (
          <li key={index}>
            {row.group && item.rows?.[index - 1]?.group !== row.group && <h4>{row.group}</h4>}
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
  )
}

function Details({
  id,
  movie,
  detail,
  actions,
  section,
  navigate,
}: Navigation & {
  id: string
  movie?: LibraryItem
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
  const meta = [data.year, duration(data.runtime), data.progress].filter(Boolean).join(' · ')
  const facts = [...(item?.facts ?? [])]
  if (isCreator(section) || section === 'movies' || section === 'tvshows')
    facts.push({ label: 'Monitored', value: data.monitored ? 'Yes' : 'No' })
  if (!isCreator(section)) facts.push({ label: 'Requested', value: data.requested ? 'Yes' : 'No' })
  if (data.addedAt)
    facts.push({ label: 'Added', value: new Date(data.addedAt).toLocaleDateString() })
  return (
    <>
      <div className="feature">
        <Poster movie={data} section={section} />
        <div>
          <h3>{data.title}</h3>
          {creator ? (
            <button className="byline" onClick={() => navigate(creator.section, creator.id)}>
              {creator.title}
              <ChevronRight />
            </button>
          ) : (
            data.subtitle && <p>{data.subtitle}</p>
          )}
          {meta && <p className="meta">{meta}</p>}
          {data.genres.length > 0 && <p>{data.genres.join(', ')}</p>}
          {Number(data.rating) > 0 && (
            <p className="rating">
              <Star />
              {Number(data.rating).toFixed(1)} / 10
            </p>
          )}
          {!isCreator(section) && <Availability movie={data} />}
        </div>
      </div>
      {item && <MediaActions item={item} />}
      {item && actions?.(item, section)}
      {data.overview && <p className="synopsis">{data.overview}</p>}
      <dl>
        {facts.map(({ label, value }) => (
          <Fragment key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </Fragment>
        ))}
        {file && (
          <>
            <dt>File</dt>
            <dd>{file.path}</dd>
            {file.size != null && (
              <>
                <dt>Size</dt>
                <dd>{(Number(file.size) / 1024 ** 3).toFixed(2)} GiB</dd>
              </>
            )}
            {file.summary && (
              <>
                <dt>Quality</dt>
                <dd>{file.summary}</dd>
              </>
            )}
          </>
        )}
      </dl>
      {item && <Related item={item} navigate={navigate} />}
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

const groups = {
  All: () => true,
  Available: (movie: LibraryItem) => movie.hasFile && !movie.partial,
  Partial: (movie: LibraryItem) => !!movie.partial,
  Missing: (movie: LibraryItem) => !movie.hasFile && !movie.partial,
  Monitored: (movie: LibraryItem) => movie.monitored,
  Unmonitored: (movie: LibraryItem) => !movie.monitored,
  Requested: (movie: LibraryItem) => movie.requested,
}

const sorts = {
  'Title A–Z': (a: LibraryItem, b: LibraryItem) => a.title.localeCompare(b.title),
  'Added recently': (a: LibraryItem, b: LibraryItem) =>
    (Date.parse(b.addedAt) || 0) - (Date.parse(a.addedAt) || 0),
  'Release year': (a: LibraryItem, b: LibraryItem) => (b.year ?? 0) - (a.year ?? 0),
  'Top rated': (a: LibraryItem, b: LibraryItem) => (b.rating ?? 0) - (a.rating ?? 0),
}

type View = {
  query: string
  genre: string
  group: keyof typeof groups
  sort?: keyof typeof sorts
  limit: number
  scroll: number
}
type Views = Partial<Record<Section, View>>

function Collection({
  movies,
  section,
  navigate,
  views,
  defaultSort,
}: Navigation & { movies: LibraryItem[]; views: Views; defaultSort?: string }) {
  const saved = views[section]
  const [query, setQuery] = useState(saved?.query ?? '')
  const [genre, setGenre] = useState(saved?.genre ?? '')
  const [group, setGroup] = useState<keyof typeof groups>(saved?.group ?? 'All')
  const [override, setSort] = useState<keyof typeof sorts | undefined>(saved?.sort)
  const sort =
    override ??
    (defaultSort === 'Recently Added'
      ? 'Added recently'
      : defaultSort === 'Highest Rated'
        ? 'Top rated'
        : defaultSort === 'Newest Year'
          ? 'Release year'
          : 'Title A–Z')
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
    views[section] = { query, genre, group, sort: override, limit, scroll: window.scrollY }
  }, [section, views, query, genre, group, override, limit])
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
  const matches = useMemo(
    () =>
      movies.filter(
        (m) =>
          (!genre || m.genres.includes(genre)) &&
          [m.title, m.subtitle, m.creator?.title]
            .join(' ')
            .toLowerCase()
            .includes(query.trim().toLowerCase())
      ),
    [movies, genre, query]
  )
  const visible = useMemo(
    () => matches.filter(groups[group]).sort(sorts[sort]),
    [matches, group, sort]
  )
  const tabs = useMemo(() => {
    const keys: Array<keyof typeof groups> = creator
      ? ['All', 'Monitored', 'Unmonitored']
      : ['All', 'Available', 'Missing', 'Requested']
    if (section === 'tvshows' || section === 'albums') keys.splice(2, 0, 'Partial')
    return keys.map((name) => ({ name, count: matches.filter(groups[name]).length }))
  }, [matches, section, creator])
  const sortNames = (Object.keys(sorts) as Array<keyof typeof sorts>).filter((name) => {
    if (name === sort) return true
    if (name === 'Top rated') return movies.some((m) => Number(m.rating) > 0)
    if (name === 'Release year') return movies.some((m) => m.year)
    if (name === 'Added recently') return movies.some((m) => m.addedAt)
    return true
  })
  function chooseView(value: boolean) {
    setList(value)
    preference('view', value ? 'list' : 'grid')
  }
  return (
    <>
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
              onChange={(e) => setSort(e.target.value as keyof typeof sorts)}
            >
              {sortNames.map((name) => (
                <option key={name} value={name}>
                  {creator && name === 'Title A–Z' ? 'Name A–Z' : name}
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
      <div className="tabs">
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
              <button className="movie" key={movie.id} onClick={() => navigate(section, movie.id)}>
                <Poster movie={movie} section={section} />
                <strong title={movie.title}>{movie.title}</strong>
                <span className="year">
                  {(creator && movie.progress) ||
                    movie.subtitle ||
                    movie.creator?.title ||
                    movie.year ||
                    '—'}
                </span>
                <span className="runtime">
                  {movie.subtitle && movie.year ? movie.year : duration(movie.runtime)}
                </span>
                <span className="genres">{movie.genres.join(', ')}</span>
                <span className="score" title={movie.progress}>
                  {movie.progress && !creator ? (
                    <>
                      <span className="sr">{movie.progress}</span>
                      <span aria-hidden="true">
                        {movie.progress.replace(/ (tracks|episodes)$/, '').replace(' / ', '/')}
                      </span>
                    </>
                  ) : (
                    Number(movie.rating) > 0 && (
                      <>
                        <Star />
                        {Number(movie.rating).toFixed(1)}
                      </>
                    )
                  )}
                </span>
                {!creator && <Availability movie={movie} />}
              </button>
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
              }}
            >
              Clear filters
            </button>
          ) : (
            <p>Add {noun} in Hamster, then refresh this library.</p>
          )}
        </div>
      )}
    </>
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
  const profile = useQuery({
    queryKey: ['profile', user?.id],
    enabled: !!user && !!api,
    queryFn: ({ signal }) =>
      api!<{ librarySorts: Record<string, string> }>('user/profile', undefined, signal),
  })
  const viewKey = section === 'tvshows' ? 'tv' : section === 'artists' ? 'music' : section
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
    <Playback userId={user.id} checkSession={checkSession} closeDetails={() => navigate(section)}>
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
              <span className="page-title">{page ?? 'Library'}</span>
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
                    className="primary scan-preview"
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
            {page && context ? (
              <ToolPage key={page} page={page} context={context} />
            ) : movies ? (
              <Collection
                key={section}
                movies={movies}
                section={section}
                navigate={navigate}
                views={views.current}
                defaultSort={profile.data?.librarySorts?.[viewKey]}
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
