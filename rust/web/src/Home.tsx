import { useQueries, useQueryClient, type UseQueryResult } from '@tanstack/react-query'
import { useDeferredValue, useMemo, useState } from 'react'
import {
  ArrowRight,
  BookOpen,
  CheckCircle2,
  ChevronRight,
  CircleDashed,
  CircleDot,
  Disc3,
  Film,
  MicVocal,
  RefreshCw,
  Search,
  Shuffle,
  Tv,
  UserRound,
} from 'lucide-react'
import type { Api } from './api'
import { asItem, type RecordData } from './catalog'
import { sections, type LibraryItem, type Section, type User } from './types'
import './home.css'

type Props = { request: Api; user: User; open: (section: Section, id: string) => void }
type Entry = { item: LibraryItem; section: Section; search: string; title: string; added: number }
const types = {
  movies: { label: 'Movies', name: 'Movie', icon: Film },
  tvshows: { label: 'TV shows', name: 'TV show', icon: Tv },
  albums: { label: 'Albums', name: 'Album', icon: Disc3 },
  artists: { label: 'Artists', name: 'Artist', icon: MicVocal },
  books: { label: 'Books', name: 'Book', icon: BookOpen },
  authors: { label: 'Authors', name: 'Author', icon: UserRound },
}
function isCreator(section: Section) {
  return section === 'authors' || section === 'artists'
}
function availability(item: LibraryItem) {
  return item.partial ? 'Partial' : item.hasFile ? 'Available' : 'Missing'
}
const status = {
  Available: { icon: CheckCircle2, color: 'complete' },
  Partial: { icon: CircleDot, color: 'partial' },
  Missing: { icon: CircleDashed, color: 'missing' },
}

function normalize(text: string) {
  return text.normalize('NFKD').replace(/\p{M}/gu, '').toLowerCase().replace(/ß/g, 'ss').trim()
}

// Keep the six query keys and values identical to the collection screen. Index
// just the searchable fields locally and never send a search phrase to a provider.
function combine(results: UseQueryResult<LibraryItem[]>[]) {
  return {
    items: results.map((result) => result.data),
    errors: sections.filter((_, index) => results[index].isError),
    loading: results.some((result) => result.isPending),
    fetching: results.some((result) => result.isFetching),
  }
}

function Art({ entry }: { entry: Entry }) {
  const { item, section } = entry
  const [failed, setFailed] = useState('')
  const Icon = types[section].icon
  return (
    <span aria-hidden="true" className={'home-art ' + section}>
      {item.posterUrl && item.posterUrl !== failed ? (
        <img
          alt=""
          src={item.posterUrl}
          loading="lazy"
          decoding="async"
          referrerPolicy="no-referrer"
          onError={() => setFailed(item.posterUrl!)}
        />
      ) : (
        <Icon />
      )}
    </span>
  )
}

function Result({ entry, open }: { entry: Entry; open: Props['open'] }) {
  const { item, section } = entry
  const state = availability(item)
  const { icon: Icon, color } = status[state]
  return (
    <button className="home-result" onClick={() => open(section, item.id)}>
      <Art entry={entry} />
      <span className="home-copy">
        <strong title={item.title}>{item.title}</strong>
        <small>
          {[types[section].name, item.subtitle, item.year, item.progress]
            .filter(Boolean)
            .join(' · ')}
        </small>
      </span>
      {!isCreator(section) && (
        <span className={'home-state ' + color} title={state}>
          <Icon />
          <span>{state}</span>
        </span>
      )}
      <ChevronRight />
    </button>
  )
}

const filters = ['All', 'Available', 'Requested', 'Missing', 'Partial'] as const
type Filter = (typeof filters)[number]

export default function Home({ request, user, open }: Props) {
  const [query, setQuery] = useState('')
  const [section, setSection] = useState<Section | ''>('')
  const [filter, setFilter] = useState<Filter>('All')
  const [limit, setLimit] = useState(40)
  const [browse, setBrowse] = useState(false)
  const client = useQueryClient()
  const refresh = () => client.refetchQueries({ queryKey: ['library', user.id], type: 'active' })
  const term = useDeferredValue(normalize(query))
  const { items, errors, loading, fetching } = useQueries({
    queries: sections.map((key) => ({
      queryKey: ['library', user.id, key],
      queryFn: async ({ signal }: { signal: AbortSignal }) => {
        const path = key === 'books' ? 'books?library=1' : key
        const rows = await request<RecordData[]>(path, undefined, signal)
        return rows.map((row) => asItem(key, row))
      },
    })),
    combine,
  })
  const index = useMemo(
    () =>
      items
        .flatMap((rows, i) =>
          (rows ?? []).map((item) => ({
            section: sections[i],
            item,
            title: normalize(item.title),
            search: normalize(
              [item.title, item.subtitle, item.creator?.title, item.year, ...item.genres]
                .filter(Boolean)
                .join(' ')
            ),
            added: Date.parse(item.addedAt) || 0,
          }))
        )
        .sort((a, b) => b.added - a.added || a.title.localeCompare(b.title)),
    [items]
  )
  const matches = useMemo(() => {
    const words = term.split(/\s+/)
    const subset = index.filter(
      (e) => (!section || section === e.section) && words.every((word) => e.search.includes(word))
    )
    if (term) {
      const score = (e: Entry) =>
        e.title === term ? 3 : e.title.startsWith(term) ? 2 : e.title.includes(term) ? 1 : 0
      subset.sort((a, b) => score(b) - score(a))
    }
    const titles = subset.filter((entry) => !isCreator(entry.section))
    return {
      All: subset,
      Available: titles.filter((e) => availability(e.item) === 'Available'),
      Requested: titles.filter((e) => e.item.requested),
      Missing: titles.filter((e) => availability(e.item) === 'Missing'),
      Partial: titles.filter((e) => e.item.partial),
      Recent: titles.filter((e) => e.added > 0).slice(0, 6),
    }
  }, [term, index, section])
  const shown = matches[filter]
  const overview = !browse && !term && !section && filter === 'All'
  function show(next: Filter) {
    setFilter(next)
    setLimit(40)
    setBrowse(true)
  }
  function reset() {
    setQuery('')
    setFilter('All')
    setSection('')
    setLimit(40)
    setBrowse(false)
  }
  function random() {
    const available = matches.Available
    const pick = available[Math.floor(Math.random() * available.length)]
    if (pick) open(pick.section, pick.item.id)
  }
  function row(entry: Entry) {
    return <Result entry={entry} key={entry.section + entry.item.id} open={open} />
  }
  return (
    <section className="home" aria-label="Library overview">
      <div className="home-tools">
        <label className="home-search">
          <Search />
          <input
            type="search"
            aria-label="Search library"
            placeholder="Search titles, people, genres or years"
            value={query}
            onChange={(event) => {
              setQuery(event.target.value)
              setLimit(40)
            }}
          />
        </label>
        <select
          aria-label="Collection"
          value={section}
          onChange={(event) => {
            setSection(event.target.value as Section | '')
            setFilter('All')
            setLimit(40)
          }}
        >
          <option value="">All collections</option>
          {sections.map((key, i) => (
            <option key={key} value={key}>
              {types[key].label} {items[i]?.length ?? '–'}
            </option>
          ))}
        </select>
        <button
          onClick={random}
          title="Open a random available title"
          aria-label="Open a random available title"
          disabled={!matches.Available.length}
        >
          <Shuffle />
          <span>Surprise me</span>
        </button>
        <button
          className="icon"
          aria-label="Refresh collections"
          title="Refresh collections"
          disabled={fetching}
          onClick={() => {
            void refresh()
          }}
        >
          <RefreshCw />
        </button>
      </div>
      <div className="home-filters">
        {filters
          .filter((name) => name === 'All' || !section || !isCreator(section))
          .map((name) => (
            <button key={name} onClick={() => show(name)} aria-pressed={filter === name}>
              {name}
              <span>{matches[name].length}</span>
            </button>
          ))}
      </div>
      {errors.length > 0 && (
        <p role="alert">
          Couldn’t load {errors.map((key) => types[key].label).join(', ')}.
          <button
            disabled={fetching}
            onClick={() => {
              void refresh()
            }}
          >
            Retry
          </button>
        </p>
      )}
      {loading && <p role="status">Loading collections…</p>}
      {!loading && !index.length && !errors.length && (
        <div className="empty">
          <Film />
          <h2>Your library is empty</h2>
          <p>Add titles in Hamster to see them here.</p>
        </div>
      )}
      {index.length > 0 &&
        (overview ? (
          <>
            <div className="home-heading">
              <h2>{matches.Recent.length ? 'Recently added' : 'Library'}</h2>
              <button onClick={() => show('All')}>
                Browse all <ArrowRight />
              </button>
            </div>
            {matches.Recent.length > 0 && (
              <div className="home-recent">
                {matches.Recent.map((entry) => (
                  <button
                    key={entry.section + entry.item.id}
                    onClick={() => open(entry.section, entry.item.id)}
                  >
                    <Art entry={entry} />
                    <strong title={entry.item.title}>{entry.item.title}</strong>
                    <small>
                      {[types[entry.section].name, entry.item.year].filter(Boolean).join(' · ')}
                    </small>
                  </button>
                ))}
              </div>
            )}
            <div className="home-columns">
              {(['Requested', 'Partial', 'Missing'] as const).map((name) => (
                <section key={name}>
                  <div className="home-heading">
                    <h2>{name}</h2>
                    {matches[name].length > 0 && (
                      <button
                        aria-label={'View all ' + name.toLowerCase()}
                        onClick={() => show(name)}
                      >
                        {matches[name].length} <ArrowRight />
                      </button>
                    )}
                  </div>
                  {matches[name].slice(0, 4).map(row)}
                  {!matches[name].length && !loading && (
                    <p>
                      {name === 'Requested'
                        ? 'No requests'
                        : name === 'Partial'
                          ? 'No partial albums or shows'
                          : 'No missing titles'}
                    </p>
                  )}
                </section>
              ))}
            </div>
          </>
        ) : (
          <>
            <div className="home-heading">
              <h2 role="status">
                {shown.length} {shown.length === 1 ? 'result' : 'results'}
              </h2>
              <button onClick={reset}>Back to overview</button>
            </div>
            <div className="home-results">{shown.slice(0, limit).map(row)}</div>
            {shown.length > limit && (
              <button className="more" onClick={() => setLimit(limit + 40)}>
                Show more ({shown.length - limit} remaining)
              </button>
            )}
            {!shown.length && !loading && (
              <div className="empty">
                <Search />
                <h2>No matches</h2>
                <button onClick={reset}>Clear filters</button>
              </div>
            )}
          </>
        ))}
    </section>
  )
}
