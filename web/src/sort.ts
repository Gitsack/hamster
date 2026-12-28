import type { LibraryItem, Section } from './types'

type SortValue = string | number | null | undefined
type Rule = { value: (item: LibraryItem) => SortValue; descending?: boolean; views?: string[] }
export const views: Record<Section, string> = {
  movies: 'movies',
  tvshows: 'tv',
  albums: 'albums',
  artists: 'music',
  books: 'books',
  authors: 'authors',
}
// Shared with the server's SQL sorts (crates/music/src/files.sql, crates/watchlist/src/missing.sql):
// leading punctuation and an English article do not decide where a title files.
export function sortKey(text: string) {
  const key = text
    .trim()
    .replace(/^[\s\p{P}\p{S}]+/u, '')
    .replace(/^(the|an|a)\s+(?=\S)/i, '')
  return key || text
}
const title = (item: LibraryItem) => sortKey(item.sortName || item.title)
const added = (item: LibraryItem) => Date.parse(item.addedAt) || null
const year = (item: LibraryItem) => item.year
const years = ['movies', 'tv', 'albums', 'books', 'books-files']
const rules: Record<string, Rule> = {
  'Name (A–Z)': { value: title },
  'Name (Z–A)': { value: title, descending: true },
  'Recently Added': { value: added, descending: true },
  'Oldest Added': { value: added },
  'Recently Imported': {
    value: (m) => Date.parse(m.fileAddedAt || '') || null,
    descending: true,
    views: ['movies'],
  },
  'Newest Year': { value: year, descending: true, views: years },
  'Oldest Year': { value: year, views: years },
  'Highest Rated': { value: (m) => m.rating, descending: true, views: ['movies', 'tv'] },
  'Shortest Runtime': { value: (m) => m.runtime || null, views: ['movies'] },
  'Longest Runtime': { value: (m) => m.runtime || null, descending: true, views: ['movies'] },
  'Episode Count': { value: (m) => m.episodeCount, descending: true, views: ['tv'] },
  'Album Count': { value: (m) => m.albumCount, descending: true, views: ['music'] },
  'Book Count': { value: (m) => m.bookCount, descending: true, views: ['authors'] },
  'Artist': { value: (m) => m.subtitle && sortKey(m.subtitle), views: ['albums'] },
  'Author': { value: (m) => m.subtitle && sortKey(m.subtitle), views: ['books', 'books-files'] },
  'File Size': { value: (m) => Number(m.file?.size), descending: true, views: ['books-files'] },
}
export function sortOptions(view: string) {
  if (view === 'missing') return ['Name (A–Z)', 'Name (Z–A)', 'Media Type']
  if (view === 'music-files')
    return [
      'Artist',
      'Name (A–Z)',
      'Name (Z–A)',
      'Recently Added',
      'Oldest Added',
      'Album',
      'File Size',
    ]
  return Object.keys(rules).filter((name) => !rules[name].views || rules[name].views.includes(view))
}

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })
export function sorted(items: LibraryItem[], sort: string, files = false) {
  const { value, descending } = rules[sort]
  const byDate = files && value === added
  const missing = (v: SortValue) => v == null || v === '' || Number.isNaN(v)
  return items
    .map((item) => ({ item, v: byDate ? Date.parse(item.fileAddedAt || '') : value(item) }))
    .sort(({ item: a, v: x }, { item: b, v: y }) => {
      if (missing(x) !== missing(y)) return missing(x) ? 1 : -1
      const diff = missing(x)
        ? 0
        : typeof x === 'number' && typeof y === 'number'
          ? x - y
          : collator.compare(String(x), String(y))
      return (descending ? -diff : diff) || collator.compare(title(a), title(b))
    })
    .map((entry) => entry.item)
}
