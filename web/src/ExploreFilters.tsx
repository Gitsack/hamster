import { useState, type ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Bookmark, BookmarkCheck, SlidersHorizontal, X } from 'lucide-react'
import type { Browser } from './Explore'
import './ExploreFilters.css'

type Search = { label: string; query: string }
type Service = { id: number; name: string }
const fields = [
  'genreId',
  'year',
  'minRating',
  'language',
  'maxRuntime',
  'region',
  'providerId',
  'sortBy',
]

// Only copy discovery filters. Never replay a page number, search term or foreign route.
export function filterQuery(input: URLSearchParams | FormData) {
  const query = new URLSearchParams()
  for (const field of fields) {
    const value = input.get(field)
    if (typeof value === 'string' && value && !(field === 'sortBy' && value === 'popularity.desc'))
      query.set(field, value)
  }
  return query
}

function readSaved(key: string): Search[] {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(key) || '[]')
    return Array.isArray(parsed)
      ? parsed.filter((s) => typeof s?.label === 'string' && typeof s.query === 'string')
      : []
  } catch {
    return []
  }
}

function options(codes: string, type: 'language' | 'region') {
  const display = new Intl.DisplayNames('en', { type })
  return codes
    .split(' ')
    .map((code) => ({ code, name: display.of(code) ?? code }))
    .sort((a, b) => a.name.localeCompare(b.name))
}
const languages = options(
  'ar bg bn ca cs da de el en es et fa fi fr he hi hr hu id is it ja kn ko lt lv ml mr ms nl no pa pl pt ro ru sk sl sr sv ta te th tl tr uk ur vi zh',
  'language'
)
const regions = options(
  'AE AL AR AT AU BA BE BG BO BR CA CH CL CO CR CY CZ DE DK DO EC EE EG ES FI FR GB GR GT HK HN HR HU ID IE IL IN IS IT JP KR LT LU LV MD MK MT MX MY NL NO NZ PE PH PK PL PT PY RO RS RU SA SE SG SI SK TH TR TW UA US UY VE VN ZA',
  'region'
)

export function sortOptions(kind: Browser['kind']): Record<string, string> {
  return {
    'popularity.desc': 'Popular',
    [kind === 'movies' ? 'primary_release_date.desc' : 'first_air_date.desc']: 'Newest',
    'vote_average.desc': 'Top rated',
    ...(kind === 'movies' ? { 'revenue.desc': 'Revenue' } : {}),
  }
}

type Props = {
  context: Browser
  genres: Record<string, number>
  applied?: URLSearchParams
  children: ReactNode
}

export function ExploreFilters({ context, genres, applied, children }: Props) {
  const { kind, userId, request, hideLibrary } = context
  const base = '#/tools/discover/' + kind
  const storage = 'hamster:explore:' + userId + ':' + kind
  const [saved, setSaved] = useState(() => readSaved(storage))
  const [panel, setPanel] = useState<'filters' | 'save'>()
  const [error, setError] = useState('')
  const [cleared, setCleared] = useState(false)
  const [region, setRegion] = useState(applied?.get('region') || '')
  const [provider, setProvider] = useState(applied?.get('providerId') || '')
  const list = useQuery({
    queryKey: ['services', region],
    enabled: /^[A-Z]{2}$/.test(region) && (panel === 'filters' || !!provider),
    queryFn: ({ signal }) =>
      request<{ providers: Service[] }>(
        'settings/watch-providers?region=' + region,
        undefined,
        signal
      ),
    staleTime: 900000,
  })
  const providers = list.data?.providers ?? []
  const sorts = sortOptions(kind)
  const filters = applied ?? new URLSearchParams()
  const get = (field: string) => filters.get(field) ?? ''
  const service = providers.find((p) => String(p.id) === get('providerId'))
  const summary = [
    Object.keys(genres).find((name) => String(genres[name]) === get('genreId')),
    get('year'),
    get('minRating') && get('minRating') + '+',
    languages.find((l) => l.code === get('language'))?.name,
    get('maxRuntime') && '≤ ' + get('maxRuntime') + ' min',
    get('providerId') && (service?.name || 'Service ' + get('providerId')),
    get('region'),
    sorts[get('sortBy')],
  ]
    .filter(Boolean)
    .join(' · ')
  function route(input: URLSearchParams | FormData) {
    const params = new URLSearchParams({ lane: 'filtered' })
    filterQuery(input).forEach((value, key) => params.set(key, value))
    if (hideLibrary) params.set('hide', '1')
    return params.toString()
  }
  const current = route(filters)
  const match = saved.find((s) => s.query === current)
  function write(updated: Search[]) {
    try {
      localStorage.setItem(storage, JSON.stringify(updated))
      setSaved(updated)
      setError('')
      setPanel(undefined)
    } catch {
      setError('This browser blocked storage. Your saved searches could not be updated.')
    }
  }
  function initial(field: string) {
    return cleared ? '' : get(field)
  }
  function toggleFilters() {
    setCleared(false)
    setRegion(get('region'))
    setProvider(get('providerId'))
    setPanel(panel === 'filters' ? undefined : 'filters')
  }
  return (
    <div className="explore-filters">
      <div className="explore-actions">
        <button
          onClick={toggleFilters}
          aria-expanded={panel === 'filters'}
          aria-label={'Filters' + (summary ? ', ' + summary : '')}
          title={summary || 'Filters'}
        >
          <SlidersHorizontal />
          <span>{summary || 'Filters'}</span>
        </button>
        {applied && (
          <button
            aria-label={match ? 'Remove saved search' : 'Save search'}
            title={match ? 'Remove saved search' : 'Save search'}
            aria-pressed={!!match}
            onClick={() => {
              if (match) write(saved.filter((s) => s !== match))
              else setPanel(panel === 'save' ? undefined : 'save')
            }}
          >
            {match ? <BookmarkCheck /> : <Bookmark />}
            <span>{match ? 'Saved' : 'Save search'}</span>
          </button>
        )}
        {children}
      </div>
      {panel === 'filters' && (
        <form
          key={String(cleared)}
          className="explore-refine"
          onSubmit={(event) => {
            event.preventDefault()
            location.hash = base + '?' + route(new FormData(event.currentTarget))
            setPanel(undefined)
          }}
        >
          <label>
            Genre
            <select name="genreId" defaultValue={initial('genreId')}>
              <option value="">All genres</option>
              {Object.entries(genres).map(([name, id]) => (
                <option key={id} value={id}>
                  {name}
                </option>
              ))}
            </select>
          </label>
          <label>
            {kind === 'movies' ? 'Release year' : 'Debut year'}
            <input
              type="number"
              inputMode="numeric"
              name="year"
              min={1870}
              max={2100}
              placeholder="Any year"
              defaultValue={initial('year')}
            />
          </label>
          <label>
            Min. rating
            <input
              type="number"
              inputMode="decimal"
              name="minRating"
              min={0}
              max={10}
              step={0.1}
              placeholder="Out of 10"
              defaultValue={initial('minRating')}
            />
          </label>
          <label>
            {kind === 'movies' ? 'Max. runtime' : 'Max. episode'}
            <input
              type="number"
              inputMode="numeric"
              name="maxRuntime"
              min={1}
              max={1440}
              placeholder="Minutes"
              defaultValue={initial('maxRuntime')}
            />
          </label>
          <label>
            Original language
            <select name="language" defaultValue={initial('language')}>
              <option value="">All languages</option>
              {languages.map((l) => (
                <option value={l.code} key={l.code}>
                  {l.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            Watch region
            <select
              name="region"
              value={region}
              onChange={(event) => {
                setRegion(event.target.value)
                setProvider('')
              }}
            >
              <option value="">Anywhere</option>
              {regions.map((r) => (
                <option value={r.code} key={r.code}>
                  {r.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            Service
            <select
              name="providerId"
              value={provider}
              disabled={!region}
              onChange={(event) => setProvider(event.target.value)}
            >
              <option value="">
                {!region ? 'Pick a region' : list.isFetching ? 'Loading…' : 'All services'}
              </option>
              {provider && !providers.some((p) => String(p.id) === provider) && (
                <option value={provider}>Service {provider}</option>
              )}
              {providers.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </label>
          <label>
            Sort by
            <select name="sortBy" defaultValue={initial('sortBy') || 'popularity.desc'}>
              {Object.entries(sorts).map(([id, label]) => (
                <option value={id} key={id}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          <div>
            {region &&
              (list.isError ? (
                <button type="button" onClick={() => void list.refetch()}>
                  Retry services
                </button>
              ) : (
                <small>Availability by JustWatch via TMDB</small>
              ))}
            <button
              type="button"
              onClick={(e) => {
                e.currentTarget.form!.reset()
                setCleared(true)
                setRegion('')
                setProvider('')
              }}
            >
              Clear
            </button>
            <button className="primary">Show results</button>
          </div>
        </form>
      )}
      {panel === 'save' && (
        <form
          className="explore-name"
          onSubmit={(event) => {
            event.preventDefault()
            const label = String(new FormData(event.currentTarget).get('name')).trim()
            if (label) write([{ label, query: current }, ...saved])
          }}
        >
          <input
            aria-label="Search name"
            name="name"
            autoFocus
            required
            maxLength={100}
            pattern=".*\S.*"
            defaultValue={(
              (summary || 'Popular') + (hideLibrary ? ' · Outside library' : '')
            ).slice(0, 100)}
          />
          <button className="primary">Save on this device</button>
        </form>
      )}
      {error && <p role="alert">{error}</p>}
      {!applied && saved.length > 0 && (
        <div className="explore-saved" role="group" aria-label="Saved searches">
          <BookmarkCheck aria-hidden="true" />
          {saved.map((s) => (
            <div key={s.query}>
              <a href={base + '?' + s.query} title={s.label}>
                {s.label}
              </a>
              <button
                className="icon"
                aria-label={'Remove ' + s.label}
                onClick={() => write(saved.filter((v) => v !== s))}
              >
                <X />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  )
}
