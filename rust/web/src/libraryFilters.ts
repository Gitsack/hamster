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
