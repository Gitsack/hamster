export type Kind = 'movies' | 'tvshows' | 'albums' | 'books'
/** The latest check of a title, scheduled or started by an administrator. */
export type Check = {
  checkedAt: string
  /** Absent for titles last searched by Hamster 1.x. */
  phase?: 'checking' | 'suggested' | 'queued' | 'skipped' | 'sending' | 'hold'
  skipped?: Record<string, number> | null
  message?: string | null
  release?: string | null
  client?: string | null
}
export type Wanted = {
  section: Kind
  /** Opens the details page. Episodes open their show. */
  id: string
  itemId: string
  title: string
  subtitle: string | null
  art: string | null
  tmdbId?: string | null
  groupId: string
  groupTitle: string
  groupTotal: number
  season: number | null
  seasonTotal: number
  downloading: boolean
  search: Check | null
  /** An administrator paused its automatic retries. */
  paused?: boolean | null
  quality?: string
  cutoff?: string
}
export type Group = {
  key: string
  first: Wanted
  seasons: { season: number | null; total: number; rows: Wanted[] }[]
}

/** Fold neighbouring rows. The server keeps each group together. */
export function grouped(rows: Wanted[]) {
  const groups: Group[] = []
  for (const row of rows) {
    const key = row.section + ':' + row.groupId
    let group = groups.at(-1)
    if (group?.key !== key) groups.push((group = { key, first: row, seasons: [] }))
    let season = group.seasons.at(-1)
    if (season?.season !== row.season || !season)
      group.seasons.push((season = { season: row.season, total: row.seasonTotal, rows: [] }))
    season.rows.push(row)
  }
  return groups
}

const NO_BETTER = 'No improvement over existing file'

export function outcome(check: Check) {
  const { phase, skipped, message } = check
  if (!phase) return ''
  if (phase === 'checking') return 'Searching…'
  if (phase === 'suggested') return 'Match found' + (check.release ? ': ' + check.release : '')
  if (phase === 'queued') return 'Sent to ' + (check.client || 'the download client')
  if (phase === 'sending' || phase === 'hold') return 'Check the download client'
  if (!skipped) return message || 'Search failed'
  const reasons = Object.entries(skipped).sort((a, b) => b[1] - a[1])
  if (!reasons.length) return 'No releases found'
  if (reasons.every(([reason]) => reason === NO_BETTER)) return 'Nothing better than your file'
  const total = reasons.reduce((sum, [, n]) => sum + n, 0)
  const [reason] = reasons.find(([name]) => name !== NO_BETTER)!
  return total + (total === 1 ? ' release' : ' releases') + ' rejected: ' + reason
}
