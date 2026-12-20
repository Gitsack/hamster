import { useEffect, useRef } from 'react'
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
} from 'lucide-react'
import type { Section } from './types'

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
          <h1 key={key} aria-current="page">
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
        event.target !== search.current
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
