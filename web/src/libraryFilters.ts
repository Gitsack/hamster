import type { LibraryItem, Section } from './types'
import { isSeries } from './kinds.ts'

export type Filters = Partial<
  Record<'decade' | 'rating' | 'runtime' | 'format' | 'artwork' | 'owned', string>
>

type Field = {
  key: keyof Filters
  label: string
  choices: [string, string][]
}

function decade(item: LibraryItem) {
  return item.year ? String(Math.floor(item.year / 10) * 10) : ''
}

function format(item: LibraryItem) {
  return item.file?.format?.trim().toUpperCase() ?? ''
}

export function matchesFilters(item: LibraryItem, filters: Filters) {
  if (filters.decade && decade(item) !== filters.decade) return false
  if (filters.format && format(item) !== filters.format) return false
  if (filters.rating && !(item.rating && item.rating >= Number(filters.rating))) return false
  if (
    filters.runtime &&
    !(item.runtime && item.runtime > 0 && item.runtime <= Number(filters.runtime))
  )
    return false
  if (filters.artwork && Boolean(item.posterUrl) !== (filters.artwork === 'with')) return false
  if (filters.owned && item.hasFile !== (filters.owned === 'yes')) return false
  return true
}

// Derive options from the entire section so a selection never hides the other choices.
export function filterFields(
  section: Section,
  items: LibraryItem[],
  selected: Filters = {}
): Field[] {
  const fields: Field[] = []
  const years = new Set(items.map(decade).filter(Boolean))
  if (selected.decade) years.add(selected.decade)
  const decades = Array.from(years).sort((a, b) => Number(b) - Number(a))
  if (decades.length)
    fields.push({
      key: 'decade',
      label: 'Decade',
      choices: decades.map((year) => [year, year + 's']),
    })
  if (
    (section === 'movies' || section === 'tvshows') &&
    (selected.rating || items.some((item) => item.rating))
  )
    fields.push({
      key: 'rating',
      label: 'Rating',
      choices: [5, 6, 7, 8, 9].map((rating) => [String(rating), rating + '+ stars']),
    })
  if (section === 'movies' && (selected.runtime || items.some((item) => item.runtime)))
    fields.push({
      key: 'runtime',
      label: 'Runtime',
      choices: [60, 90, 120, 150, 180].map((minutes) => [
        String(minutes),
        'Up to ' + minutes + ' min',
      ]),
    })
  if (section === 'books') {
    const values = new Set(items.map(format).filter(Boolean))
    if (selected.format) values.add(selected.format)
    const formats = Array.from(values).sort()
    if (formats.length)
      fields.push({
        key: 'format',
        label: 'File format',
        choices: formats.map((name) => [name, name]),
      })
  }
  if (section === 'artists' || section === 'authors') {
    const noun = section === 'artists' ? 'albums' : isSeries(items[0]?.kind) ? 'issues' : 'books'
    fields.push({
      key: 'owned',
      label: 'In library',
      choices: [
        ['yes', 'Has ' + noun],
        ['no', 'No ' + noun],
      ],
    })
  }
  fields.push({
    key: 'artwork',
    label: 'Artwork',
    choices: [
      ['with', 'With artwork'],
      ['without', 'Missing artwork'],
    ],
  })
  return fields
}

const filterKeys = ['decade', 'rating', 'runtime', 'format', 'artwork', 'owned'] as const

// Music opens on the albums the user can play; a remembered choice always wins.
export function defaultGroup(section: Section, items: LibraryItem[]) {
  return section === 'albums' && items.some((item) => item.hasFile && !item.partial)
    ? 'Available'
    : 'All'
}

type SavedView = { group?: string; filters: Filters }

// Read a tab and filters saved by an earlier visit, ignoring anything malformed.
// "Downloading" only makes sense while something downloads, so it never comes back.
export function savedView(raw: string | null, groups: readonly string[]): SavedView {
  let data: unknown
  try {
    data = JSON.parse(raw ?? '')
  } catch {
    return { filters: {} }
  }
  const view = (data && typeof data === 'object' ? data : {}) as Record<string, unknown>
  const source = (view.filters && typeof view.filters === 'object' ? view.filters : {}) as Record<
    string,
    unknown
  >
  const filters: Filters = {}
  for (const key of filterKeys)
    if (typeof source[key] === 'string' && source[key]) filters[key] = source[key]
  const group =
    typeof view.group === 'string' && view.group !== 'Downloading' && groups.includes(view.group)
      ? view.group
      : undefined
  return { group, filters }
}

// What to save after the user picked a tab or filters: only what they chose.
// A default tab is never written, and "Downloading" keeps the earlier choice.
export function chosenView(
  raw: string | null,
  groups: readonly string[],
  choice: Partial<SavedView>
) {
  const view = savedView(raw, groups)
  if (choice.group && choice.group !== 'Downloading') view.group = choice.group
  if (choice.filters) view.filters = choice.filters
  return JSON.stringify(view)
}
