import { useId, useState } from 'react'
import { ArrowDown, ArrowUp, SlidersHorizontal } from 'lucide-react'
import {
  DEFAULT_SORT,
  NO_FILTERS,
  SORTS,
  activeFilters,
  resolutions,
  sizeLimits,
  type Filters,
  type Release,
  type Sort,
  type SortKey,
} from './releases'

type Props = {
  releases: Release[]
  filters: Filters
  setFilters: (filters: Filters) => void
  sort: Sort
  setSort: (sort: Sort) => void
  seeders: boolean
  /** Results of a library title are ranked by its quality profile. */
  ranked: boolean
  disabled: boolean
}

function flip(sort: Sort): Sort {
  return { ...sort, dir: sort.dir === 'asc' ? 'desc' : 'asc' }
}

export function ReleaseControls({
  releases,
  filters,
  setFilters,
  sort,
  setSort,
  seeders,
  ranked,
  disabled,
}: Props) {
  const [open, setOpen] = useState(false)
  const panel = useId()
  const active = activeFilters(filters)
  const change = (part: Partial<Filters>) => setFilters({ ...filters, ...part })
  const keep = <T,>(list: T[], value: T) =>
    value && !list.includes(value) ? [...list, value] : list
  const indexers = keep([...new Set(releases.map((r) => r.indexer))].sort(), filters.indexer)
  const sizes = keep(sizeLimits(releases), filters.maxSize)
  const heights = keep(resolutions(releases), filters.resolution)
  const rejected = releases.filter((r) => r.accepted === false).length
  const Arrow = sort.dir === 'asc' ? ArrowUp : ArrowDown
  const direction = SORTS[sort.key][sort.dir]
  return (
    <div className="release-controls">
      <div className="release-sort">
        <label>
          <span aria-hidden="true">Sort by</span>
          <select
            aria-label="Sort releases"
            value={sort.key}
            onChange={(e) => {
              const key = e.target.value as SortKey
              setSort({ key, dir: SORTS[key].first })
            }}
          >
            {(Object.keys(SORTS) as SortKey[])
              .filter((key) => key !== 'seeders' || seeders || sort.key === key)
              .map((key) => (
                <option key={key} value={key}>
                  {key === 'best' && !ranked ? 'Indexer order' : SORTS[key].label}
                </option>
              ))}
          </select>
        </label>
        {sort.key !== 'best' && (
          <button
            aria-label={'Sort direction: ' + direction}
            title="Reverse the order"
            onClick={() => setSort(flip(sort))}
          >
            <Arrow />
            {direction}
          </button>
        )}
        <button
          className="release-filter-toggle"
          aria-expanded={open}
          aria-controls={panel}
          onClick={() => setOpen(!open)}
        >
          <SlidersHorizontal />
          Filters{active > 0 && ' · ' + active}
        </button>
        {(active > 0 || sort.key !== DEFAULT_SORT.key) && (
          <button
            className="release-reset"
            disabled={disabled}
            onClick={() => {
              setFilters(NO_FILTERS)
              setSort(DEFAULT_SORT)
            }}
          >
            Reset
          </button>
        )}
      </div>
      <div className="release-filters" id={panel} data-open={open}>
        <input
          type="search"
          aria-label="Filter results"
          value={filters.text}
          placeholder="Filter by name"
          disabled={disabled}
          onChange={(e) => change({ text: e.target.value })}
        />
        {(heights.length > 1 || filters.resolution) && (
          <select
            aria-label="Resolution"
            value={filters.resolution}
            disabled={disabled}
            onChange={(e) => change({ resolution: e.target.value })}
          >
            <option value="">Any resolution</option>
            {heights.map((value) => (
              <option key={value}>{value}</option>
            ))}
          </select>
        )}
        {sizes.length > 0 && (
          <select
            aria-label="Maximum size"
            value={filters.maxSize}
            disabled={disabled}
            onChange={(e) => change({ maxSize: Number(e.target.value) })}
          >
            <option value={0}>Any size</option>
            {sizes.map((value) => (
              <option key={value} value={value}>
                Up to {value} GiB
              </option>
            ))}
          </select>
        )}
        {(indexers.length > 1 || filters.indexer) && (
          <select
            aria-label="Filter by indexer"
            value={filters.indexer}
            disabled={disabled}
            onChange={(e) => change({ indexer: e.target.value })}
          >
            <option value="">All indexers</option>
            {indexers.map((name) => (
              <option key={name}>{name}</option>
            ))}
          </select>
        )}
        {(filters.protocol || new Set(releases.map((r) => r.protocol)).size > 1) && (
          <select
            aria-label="Protocol"
            value={filters.protocol}
            disabled={disabled}
            onChange={(e) => change({ protocol: e.target.value })}
          >
            <option value="">All protocols</option>
            <option value="usenet">Usenet</option>
            <option value="torrent">Torrent</option>
          </select>
        )}
        {ranked && (rejected > 0 || filters.matchesOnly) && (
          <button
            aria-pressed={filters.matchesOnly}
            disabled={disabled}
            onClick={() => change({ matchesOnly: !filters.matchesOnly })}
          >
            Matches only
          </button>
        )}
      </div>
    </div>
  )
}

/** Column headings of the wide layout. Phones use the sort menu instead. */
export function ReleaseColumns({
  sort,
  setSort,
  seeders,
}: Pick<Props, 'sort' | 'setSort' | 'seeders'>) {
  const keys: SortKey[] = [
    'title',
    'size',
    'grabs',
    ...(seeders ? ['seeders' as const] : []),
    'age',
  ]
  return (
    <div className="release-columns" role="group" aria-label="Sort by column">
      {keys.map((key) => {
        const active = sort.key === key
        const Arrow = sort.dir === 'asc' ? ArrowUp : ArrowDown
        return (
          <button
            key={key}
            aria-pressed={active}
            aria-label={
              'Sort by ' +
              SORTS[key].label.toLowerCase() +
              (active ? ', ' + SORTS[key][sort.dir] : '')
            }
            onClick={() => setSort(active ? flip(sort) : { key, dir: SORTS[key].first })}
          >
            {key === 'title' ? 'Release' : SORTS[key].label}
            {active && <Arrow />}
          </button>
        )
      })}
    </div>
  )
}
