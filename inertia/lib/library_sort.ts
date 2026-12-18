const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })

type SortValue = string | number | null | undefined

interface SortOption<T> {
  label: string
  value: (item: T) => SortValue
  descending?: boolean
}

export function timestamp(date: string | null | undefined) {
  const time = date ? Date.parse(date) : Number.NaN
  return Number.isFinite(time) ? time : null
}

// Keep unknown values at the end in both directions.
function compare(a: SortValue, b: SortValue, descending = false) {
  const missingA = a === null || a === undefined || a === ''
  const missingB = b === null || b === undefined || b === ''
  if (missingA || missingB) return Number(missingA) - Number(missingB)
  const order =
    typeof a === 'number' && typeof b === 'number' ? a - b : collator.compare(String(a), String(b))
  return descending ? -order : order
}

export function sortLibrary<T>(
  items: T[],
  selected: string,
  name: (item: T) => string,
  addedAt: ((item: T) => string | null | undefined) | null,
  extra: SortOption<T>[]
) {
  const options: SortOption<T>[] = [
    { label: 'Name (A–Z)', value: name },
    { label: 'Name (Z–A)', value: name, descending: true },
  ]
  if (addedAt) {
    const value = (item: T) => timestamp(addedAt(item))
    options.push(
      { label: 'Recently Added', value, descending: true },
      { label: 'Oldest Added', value }
    )
  }
  options.push(...extra)
  const sort = options.find((option) => option.label === selected) ?? options[0]

  // Parse each date only once, even for large libraries. Break ties by title.
  const sorted = items
    .map((item) => ({ item, value: sort.value(item) }))
    .sort(
      (a, b) =>
        compare(a.value, b.value, sort.descending) || collator.compare(name(a.item), name(b.item))
    )
    .map(({ item }) => item)
  return { items: sorted, options: options.map((option) => option.label), sort: sort.label }
}
