/** Sorting, filtering and comparing search results. Kept free of React so it can be tested. */

export type Release = {
  title: string
  token: string | null
  indexer: string
  size: number | null
  protocol: 'usenet' | 'torrent'
  /** Null when the indexer did not report the number. That is not the same as zero. */
  grabs?: number | null
  seeders?: number | null
  published?: string | null
  score?: number
  quality?: {
    name: string | null
    resolution?: string | null
    codec: string | null
    audioCodec: string | null
    hdr: string | null
    languages: string[]
  }
  customFormats?: { name: string; score: number }[]
  accepted?: boolean
  rejections?: string[]
}

export type SortKey = 'best' | 'grabs' | 'seeders' | 'size' | 'age' | 'title' | 'indexer'
export type Direction = 'asc' | 'desc'
export type Sort = { key: SortKey; dir: Direction }

/** The direction someone most likely wants first, and what each direction is called. */
export const SORTS: Record<
  SortKey,
  { label: string; first: Direction; asc: string; desc: string }
> = {
  best: { label: 'Best match', first: 'desc', asc: '', desc: '' },
  grabs: { label: 'Grabs', first: 'desc', asc: 'Fewest first', desc: 'Most first' },
  seeders: { label: 'Seeders', first: 'desc', asc: 'Fewest first', desc: 'Most first' },
  size: { label: 'Size', first: 'desc', asc: 'Smallest first', desc: 'Largest first' },
  age: { label: 'Age', first: 'asc', asc: 'Newest first', desc: 'Oldest first' },
  title: { label: 'Title', first: 'asc', asc: 'A to Z', desc: 'Z to A' },
  indexer: { label: 'Indexer', first: 'asc', asc: 'A to Z', desc: 'Z to A' },
}
export const DEFAULT_SORT: Sort = { key: 'best', dir: 'desc' }

export type Filters = {
  text: string
  indexer: string
  protocol: string
  resolution: string
  /** GiB, or 0 for any size. */
  maxSize: number
  matchesOnly: boolean
}
export const NO_FILTERS: Filters = {
  text: '',
  indexer: '',
  protocol: '',
  resolution: '',
  maxSize: 0,
  matchesOnly: false,
}

const GIB = 1024 ** 3

/** Indexers write 0 when they do not know the size. */
export function knownSize(release: Release) {
  return release.size && release.size > 0 ? release.size : null
}

export function ageInDays(release: Release, now = Date.now()) {
  const time = release.published ? Date.parse(release.published) : NaN
  return Number.isNaN(time) ? null : Math.max(0, (now - time) / 86400000)
}

export function resolution(release: Release) {
  if (release.quality?.resolution) return release.quality.resolution
  const name = release.title.toLowerCase()
  const found = name.match(/(?:^|[^a-z0-9])(2160|1080|720|576|480)[pi](?![a-z0-9])/)
  if (found) return found[1] + 'p'
  return /(?:^|[^a-z0-9])(4k|uhd)(?![a-z0-9])/.test(name) ? '2160p' : null
}

function metric(release: Release, key: SortKey, now: number) {
  if (key === 'grabs') return release.grabs ?? null
  if (key === 'seeders') return release.seeders ?? null
  if (key === 'size') return knownSize(release)
  return ageInDays(release, now)
}

/**
 * Sorts a copy. The server already ranks by profile, so 'best' keeps its order. Releases
 * without a value come last in both directions, because unknown is neither most nor least.
 */
export function sortReleases(releases: Release[], { key, dir }: Sort): Release[] {
  if (key === 'best') return [...releases]
  const sign = dir === 'asc' ? 1 : -1
  if (key === 'title' || key === 'indexer')
    return [...releases].sort(
      (a, b) => sign * a[key].localeCompare(b[key], undefined, { numeric: true })
    )
  const now = Date.now()
  return [...releases].sort((a, b) => {
    const left = metric(a, key, now)
    const right = metric(b, key, now)
    if (left === null || right === null) return Number(left === null) - Number(right === null)
    return sign * (left - right)
  })
}

export function filterReleases(releases: Release[], filters: Filters): Release[] {
  const words = filters.text.toLocaleLowerCase().trim().split(/\s+/)
  return releases.filter((r) => {
    const size = knownSize(r)
    return (
      (!filters.protocol || r.protocol === filters.protocol) &&
      (!filters.indexer || r.indexer === filters.indexer) &&
      (!filters.resolution || resolution(r) === filters.resolution) &&
      (!filters.matchesOnly || r.accepted !== false) &&
      // A limit cannot be checked against an unknown size.
      (!filters.maxSize || (size !== null && size <= filters.maxSize * GIB)) &&
      words.every((word) => r.title.toLocaleLowerCase().includes(word))
    )
  })
}

export function activeFilters(filters: Filters) {
  return (Object.keys(NO_FILTERS) as (keyof Filters)[]).filter((key) =>
    typeof filters[key] === 'string' ? (filters[key] as string).trim() : filters[key]
  ).length
}

/** Highest first. */
export function resolutions(releases: Release[]) {
  return [...new Set(releases.map(resolution))]
    .filter((value) => value !== null)
    .sort((a, b) => parseInt(b) - parseInt(a))
}

/** Limits that would hide some of these releases, but not all of them. */
export function sizeLimits(releases: Release[]) {
  const sizes = releases.map(knownSize).filter((size) => size !== null)
  return [1, 2, 5, 10, 20, 50, 100].filter(
    (limit) => sizes.some((s) => s <= limit * GIB) && sizes.some((s) => s > limit * GIB)
  )
}

/** How many releases have no value for this sort, so the list can say why they come last. */
export function withoutValue(releases: Release[], key: SortKey) {
  if (key === 'best' || key === 'title' || key === 'indexer') return 0
  const now = Date.now()
  return releases.filter((r) => metric(r, key, now) === null).length
}

export function formatSize(bytes: number | null) {
  if (!bytes || bytes < 0) return null
  const unit = Math.min(4, Math.floor(Math.log(bytes) / Math.log(1024)))
  return (
    (bytes / 1024 ** unit).toLocaleString(undefined, { maximumFractionDigits: 1 }) +
    ' ' +
    ['B', 'KiB', 'MiB', 'GiB', 'TiB'][unit]
  )
}

export function formatAge(release: Release, now = Date.now()) {
  const days = ageInDays(release, now)
  if (days === null) return null
  if (days < 1) return 'today'
  if (days < 60) return Math.floor(days) + 'd'
  if (days < 730) return Math.floor(days / 30.44) + ' mo'
  return Math.floor(days / 365.25) + ' yr'
}

export type Proposal = {
  found: boolean
  message?: string
  confirmToken: string
  profile: string | null
  client: { name: string }
  release: Release
  runnerUp?: Release | null
  episodeId?: string | null
  sources?: number
  considered?: number
  eligible?: number
  reasons?: { reason: string; count: number }[]
  closest?: (Release & { reason: string })[]
  skippedIndexers: string[]
}

const count = (n: number, one: string, many = one + 's') =>
  n.toLocaleString() + ' ' + (n === 1 ? one : many)

/** Why the server chose this release, using only facts from its answer. */
export function whyItWins({ release, runnerUp, eligible = 1, considered = 1, profile }: Proposal) {
  const reasons = [
    'Meets every rule of ' + (profile || 'the quality profile'),
    ...(considered > 1 && eligible === 1
      ? ['The only one of ' + considered + ' releases that qualifies']
      : []),
  ]
  if (runnerUp) {
    const lead = (release.score ?? 0) - (runnerUp.score ?? 0)
    reasons.push(
      lead > 0
        ? 'Scores ' + count(lead, 'point') + ' more than the next best of ' + eligible
        : 'Same score as the next best. Its indexer has the higher priority or listed it first'
    )
  }
  for (const format of release.customFormats ?? [])
    if (format.score > 0)
      reasons.push('Preferred format ' + format.name + ' (+' + format.score + ')')
  return reasons
}

/** What speaks against it. Unknown numbers are named, never treated as zero. */
export function tradeOffs({ release, runnerUp, skippedIndexers }: Proposal) {
  const notes: string[] = []
  const size = knownSize(release)
  const other = runnerUp ? knownSize(runnerUp) : null
  if (size === null) notes.push('The indexer did not report its size')
  else if (other !== null && size > other * 1.1)
    notes.push(formatSize(size - other) + ' larger than the next best')
  if (release.protocol === 'torrent') {
    if (release.seeders == null) notes.push('The indexer did not report seeders')
    else if (release.seeders < 5)
      notes.push('Only ' + count(release.seeders, 'seeder') + ', so it may be slow or never finish')
  }
  if (release.grabs == null) notes.push('The indexer did not report grabs')
  else if (runnerUp?.grabs != null && release.grabs < runnerUp.grabs)
    notes.push(
      count(release.grabs, 'grab') + '. The next best has ' + runnerUp.grabs.toLocaleString()
    )
  for (const format of release.customFormats ?? [])
    if (format.score < 0)
      notes.push('Less wanted format ' + format.name + ' (' + format.score + ')')
  if (skippedIndexers.length)
    notes.push(skippedIndexers.join(', ') + ' did not answer, so a better release may exist')
  return notes
}

/** The end of a release name, where releases of one title differ. Starts at a whole word. */
export function releaseTail(title: string) {
  const words = title.trim().split(/(?<=[._\s])/)
  let tail = words.pop() ?? ''
  while (words.length && tail.length < 8) tail = words.pop() + tail
  if (tail.length > 24) return '…' + tail.slice(-23)
  return (words.length ? '…' : '') + tail
}
