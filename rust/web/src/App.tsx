import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import {
  ArrowDownWideNarrow,
  CheckCircle2,
  ChevronDown,
  CircleDashed,
  Film,
  FolderSearch,
  LayoutGrid,
  List,
  LogOut,
  Monitor,
  Moon,
  RefreshCw,
  Search,
  Star,
  Sun,
  X,
} from 'lucide-react'
import { HamsterIcon } from './HamsterIcon'
import type { Movie, MovieDetail, Props, ScanPreview } from './types'
import './app.css'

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
      onCancel={close}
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

function Poster({ movie }: { movie: Movie }) {
  const [failed, setFailed] = useState('')
  return (
    <span className="poster" aria-hidden="true">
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
          <Film />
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

function Availability({ movie }: { movie: Movie }) {
  const label = movie.hasFile ? 'Available' : 'Missing'
  const Icon = movie.hasFile ? CheckCircle2 : CircleDashed
  return (
    <span className={'availability ' + (movie.hasFile ? 'complete' : 'missing')} title={label}>
      <Icon />
      <span>{label}</span>
    </span>
  )
}

function Details({ movie, detail }: { movie: Movie; detail: Props['detail'] }) {
  const [item, setItem] = useState<MovieDetail>()
  const [error, setError] = useState('')
  const [attempt, retry] = useState(0)
  useEffect(() => {
    let active = true
    setError('')
    detail(movie.id)
      .then((result) => {
        if (active) setItem(result)
      })
      .catch((err) => {
        if (active) setError(message(err))
      })
    return () => {
      active = false
    }
  }, [detail, movie.id, attempt])
  const data = item ?? movie
  const file = item?.movieFile
  return (
    <>
      <div className="feature">
        <Poster movie={data} />
        <div>
          <h3>{data.title}</h3>
          <p className="meta">{[data.year, duration(data.runtime)].filter(Boolean).join(' · ')}</p>
          <p>{data.genres.join(', ')}</p>
          {Number(data.rating) > 0 && (
            <p className="rating">
              <Star />
              {Number(data.rating).toFixed(1)} / 10
            </p>
          )}
          <Availability movie={data} />
        </div>
      </div>
      {data.overview && <p className="synopsis">{data.overview}</p>}
      <dl>
        <dt>Monitored</dt>
        <dd>{data.monitored ? 'Yes' : 'No'}</dd>
        <dt>Requested</dt>
        <dd>{data.requested ? 'Yes' : 'No'}</dd>
        {movie.addedAt && (
          <>
            <dt>Added</dt>
            <dd>{new Date(movie.addedAt).toLocaleDateString()}</dd>
          </>
        )}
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
  Available: (movie: Movie) => movie.hasFile,
  Missing: (movie: Movie) => !movie.hasFile,
  Requested: (movie: Movie) => movie.requested,
}

const sorts = {
  'Title A–Z': (a: Movie, b: Movie) => a.title.localeCompare(b.title),
  'Added recently': (a: Movie, b: Movie) => Date.parse(b.addedAt) - Date.parse(a.addedAt),
  'Release year': (a: Movie, b: Movie) => (b.year ?? 0) - (a.year ?? 0),
  'Top rated': (a: Movie, b: Movie) => (b.rating ?? 0) - (a.rating ?? 0),
}

function Collection({ movies, open }: { movies: Movie[]; open: (movie: Movie) => void }) {
  const [query, setQuery] = useState('')
  const [genre, setGenre] = useState('')
  const [group, setGroup] = useState<keyof typeof groups>('All')
  const [sort, setSort] = useState<keyof typeof sorts>('Title A–Z')
  const [list, setList] = useState(() => preference('view') === 'list')
  const [limit, setLimit] = useState(60)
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
          m.title.toLowerCase().includes(query.trim().toLowerCase())
      ),
    [movies, genre, query]
  )
  const visible = useMemo(
    () => matches.filter(groups[group]).sort(sorts[sort]),
    [matches, group, sort]
  )
  const tabs = useMemo(
    () =>
      (Object.keys(groups) as Array<keyof typeof groups>).map((name) => ({
        name,
        count: matches.filter(groups[name]).length,
      })),
    [matches]
  )
  useEffect(() => setLimit(60), [group, sort, genre, query])
  function chooseView(value: boolean) {
    setList(value)
    preference('view', value ? 'list' : 'grid')
  }
  return (
    <>
      <div className="toolbar">
        <h1>Movies</h1>
        <label className="search">
          <Search />
          <input
            ref={search}
            type="search"
            aria-label="Search movies"
            placeholder="Search movies"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          {!query && <kbd>/</kbd>}
        </label>
        <div className="controls">
          <label className="select">
            <select aria-label="Genre" value={genre} onChange={(e) => setGenre(e.target.value)}>
              <option value="">All genres</option>
              {genres.map((name) => (
                <option key={name}>{name}</option>
              ))}
            </select>
            <ChevronDown />
          </label>
          <label className="select sort">
            <ArrowDownWideNarrow />
            <select
              aria-label="Sort movies"
              value={sort}
              onChange={(e) => setSort(e.target.value as keyof typeof sorts)}
            >
              {Object.keys(sorts).map((name) => (
                <option key={name}>{name}</option>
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
          <button key={name} aria-pressed={group === name} onClick={() => setGroup(name)}>
            {name}
            <span>{count}</span>
          </button>
        ))}
      </div>
      <p className="sr" role="status">
        {visible.length} movies
      </p>
      {visible.length ? (
        <>
          <div className={list ? 'list' : 'grid'}>
            {visible.slice(0, limit).map((movie) => (
              <button className="movie" key={movie.id} onClick={() => open(movie)}>
                <Poster movie={movie} />
                <strong title={movie.title}>{movie.title}</strong>
                <span className="year">{movie.year ?? '—'}</span>
                <span className="runtime">{duration(movie.runtime)}</span>
                <span className="genres">{movie.genres.join(', ')}</span>
                <span className="score">
                  {Number(movie.rating) > 0 && (
                    <>
                      <Star />
                      {Number(movie.rating).toFixed(1)}
                    </>
                  )}
                </span>
                <Availability movie={movie} />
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
          <Film />
          <h2>{movies.length ? 'No matching movies' : 'Your movie library is empty'}</h2>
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
            <p>Add movies in Hamster, then refresh this library.</p>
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
}: Props) {
  const [panel, setPanel] = useState<Movie | 'scan' | null>(null)
  const [failure, setFailure] = useState('')
  useEffect(() => {
    setPanel(null)
    setFailure('')
  }, [user?.id])
  if (!user) return <Login login={login} error={error} />
  return (
    <>
      <header>
        <div className="wrap">
          <Brand />
          <span className="crumb">Library</span>
          <div className="actions">
            {user.isAdmin && (
              <button className="primary" onClick={() => setPanel('scan')}>
                <FolderSearch />
                Scan preview
              </button>
            )}
            <button
              className="icon"
              title="Refresh library"
              aria-label="Refresh library"
              onClick={refresh}
            >
              <RefreshCw />
            </button>
            <Theme />
            <button
              className="icon"
              aria-label={'Sign out ' + user.email}
              title={'Sign out ' + user.email}
              onClick={() => logout().catch((err) => setFailure(message(err)))}
            >
              <LogOut />
            </button>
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
        {movies ? (
          <Collection movies={movies} open={setPanel} />
        ) : (
          !error && <p role="status">Loading movies…</p>
        )}
      </main>
      {panel === 'scan' && user.isAdmin && (
        <Sheet title="Scan preview" close={() => setPanel(null)}>
          <Scan roots={roots} scan={scan} />
        </Sheet>
      )}
      {panel && panel !== 'scan' && (
        <Sheet title="Movie details" close={() => setPanel(null)}>
          <Details movie={panel} detail={detail} />
        </Sheet>
      )}
    </>
  )
}
