import { useEffect, useRef, type ReactNode } from 'react'
import {
  ArrowDownWideNarrow,
  ChevronDown,
  Search,
  BookOpen,
  UserRound,
  Disc3,
  MicVocal,
  Tv,
  Film,
  Dices,
  X,
} from 'lucide-react'
import type { LibraryItem, Section } from './types'
import type { Filters, filterFields } from './libraryFilters'

export const sections = {
  movies: { label: 'Movies', singular: 'Movie', icon: Film },
  tvshows: { label: 'TV shows', singular: 'TV show', icon: Tv },
  albums: { label: 'Albums', singular: 'Album', icon: Disc3 },
  artists: { label: 'Artists', singular: 'Artist', icon: MicVocal },
  books: { label: 'Books', singular: 'Book', icon: BookOpen },
  authors: { label: 'Authors', singular: 'Author', icon: UserRound },
}

type View = Section | 'tracks'
export function Heading({ section }: { section: View }) {
  const choices: View[] =
    section === 'albums' || section === 'artists' || section === 'tracks'
      ? ['albums', 'artists', 'tracks']
      : section === 'books' || section === 'authors'
        ? ['books', 'authors']
        : [section]
  return (
    <div className={choices.length > 1 ? 'heading subtabs' : 'heading'}>
      {choices.map((key) => {
        const label = key === 'tracks' ? 'Tracks' : sections[key].label
        return key === section ? (
          <h1 key={key} aria-current="page" tabIndex={-1}>
            {label}
          </h1>
        ) : (
          <a key={key} href={key === 'tracks' ? '#/tools/tracks' : '#/' + key}>
            {label}
          </a>
        )
      })}
    </div>
  )
}

export function LibraryFilter({
  noun,
  query,
  change,
}: {
  noun: string
  query: string
  change: (value: string) => void
}) {
  const search = useRef<HTMLInputElement>(null)
  useEffect(() => {
    const focusSearch = (event: KeyboardEvent) => {
      if (
        event.key === '/' &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.altKey &&
        !document.querySelector('dialog[open]') &&
        !event.defaultPrevented &&
        !event.isComposing &&
        !(
          event.target instanceof HTMLElement &&
          (event.target.isContentEditable || event.target.matches('input, textarea, select'))
        )
      ) {
        event.preventDefault()
        search.current?.focus()
      }
    }
    window.addEventListener('keydown', focusSearch)
    return () => window.removeEventListener('keydown', focusSearch)
  }, [])
  return (
    <label className="search">
      <Search />
      <input
        ref={search}
        type="search"
        maxLength={noun === 'tracks' ? 200 : undefined}
        aria-label={'Search ' + noun}
        placeholder={'Search ' + noun}
        value={query}
        onChange={(e) => change(e.target.value)}
      />
      {!query && <kbd>/</kbd>}
    </label>
  )
}
export function LibrarySort({
  noun,
  sort,
  sortNames,
  change,
}: {
  noun: string
  sort: string
  sortNames: string[]
  change: (value: string) => void
}) {
  return (
    <label className="select sort">
      <ArrowDownWideNarrow />
      <select aria-label={'Sort ' + noun} value={sort} onChange={(e) => change(e.target.value)}>
        {sortNames.map((name) => (
          <option key={name} value={name}>
            {name}
          </option>
        ))}
      </select>
      <ChevronDown />
    </label>
  )
}

export function PickForMe({ items, open }: { items: LibraryItem[]; open: (id: string) => void }) {
  const last = useRef<string>(null)
  if (items.length < 2) return null
  return (
    <button
      className="library-pick"
      title="Open a random match"
      aria-label="Pick for me"
      onClick={() => {
        const choices = items.filter((item) => item.id !== last.current)
        const pick = choices[Math.floor(Math.random() * choices.length)]
        last.current = pick.id
        open(pick.id)
      }}
    >
      <Dices />
      <span>Pick for me</span>
    </button>
  )
}

/** A labelled choice inside the Filters panel. */
export function Choice({
  label,
  name = label,
  value,
  choices,
  change,
}: {
  label: string
  /** A longer accessible name. It must start with the visible label. */
  name?: string
  value: string
  choices: [string, string][]
  change: (value: string) => void
}) {
  return (
    <label>
      {label}
      <select aria-label={name} value={value} onChange={(event) => change(event.target.value)}>
        {choices.map(([value, title]) => (
          <option key={value} value={value}>
            {title}
          </option>
        ))}
      </select>
    </label>
  )
}

export type ActiveFilter = { key: string; title: string; remove: () => void }

/** The filters chosen in the panel, for the count and the removable chips. */
export function activeFilters(
  fields: ReturnType<typeof filterFields>,
  filters: Filters,
  change: (next: Filters) => void
): ActiveFilter[] {
  return fields.flatMap(({ key, choices }) => {
    const current = filters[key]
    if (!current) return []
    const title = choices.find(([value]) => value === current)?.[1] ?? current
    return [{ key, title, remove: () => change({ ...filters, [key]: '' }) }]
  })
}

export function LibraryRefinements({
  fields,
  filters,
  active,
  expanded,
  change,
  clear,
  before,
  after,
}: {
  fields: ReturnType<typeof filterFields>
  filters: Filters
  active: ActiveFilter[]
  expanded: boolean
  change: (next: Filters) => void
  clear?: () => void
  /** Controls a phone keeps in this panel instead of the toolbar. */
  before?: ReactNode
  after?: ReactNode
}) {
  return (
    <div
      id="library-refinements"
      className="library-refinements"
      role="group"
      aria-label={expanded ? 'More library filters' : 'Active filters'}
      hidden={!expanded && !active.length}
    >
      {expanded ? (
        <>
          {before}
          {fields.map(({ key, label, choices }) => (
            <Choice
              key={key}
              label={label}
              value={filters[key] || ''}
              choices={[['', 'Any'], ...choices]}
              change={(value) => change({ ...filters, [key]: value })}
            />
          ))}
          {after}
        </>
      ) : (
        active.map(({ key, title, remove }) => (
          <button key={key} aria-label={'Remove ' + title} onClick={remove}>
            {title} <X />
          </button>
        ))
      )}
      {active.length > 0 && clear && (
        <button className="library-reset" onClick={clear}>
          Clear filters
        </button>
      )}
    </div>
  )
}
