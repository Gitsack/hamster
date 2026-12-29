export type Counts = {
  active: number
  failed: number
  stalled?: number
  failedRoutine: number
  archived: number
  importing: number
  stuckImporting: number
  unmatchedPending: number
  unreachable?: { id: string; name: string; type: string }[]
}

/**
 * Splits the counts into what moves by itself and what needs someone. The server counts a
 * stalled transfer as active and a stuck import as importing, so nothing is added up twice.
 */
export function tally(counts?: Counts) {
  const stalled = counts?.stalled ?? 0
  const stuck = counts?.stuckImporting ?? 0
  const transfers = Math.max(0, (counts?.active ?? 0) - stalled)
  const imports = Math.max(0, (counts?.importing ?? 0) - stuck)
  const outages = counts?.unreachable?.length ?? 0
  return {
    transfers,
    imports,
    moving: transfers + imports,
    problems: (counts?.failed ?? 0) + stalled + stuck + outages,
  }
}

const activity = '#/tools/activity'
/** Imports still copying, without the stuck ones. */
export const movingImportsPath = activity + '/importing?severity=routine'

/** Every download problem once, linked to a view that lists exactly those. */
export function downloadProblems(counts?: Counts) {
  const unreachable = counts?.unreachable ?? []
  return [
    {
      id: 'failed' as const,
      count: counts?.failed ?? 0,
      one: 'failed download',
      many: 'failed downloads',
      href: activity + '/failed?severity=attention',
    },
    {
      id: 'stalled' as const,
      count: counts?.stalled ?? 0,
      one: 'stalled download',
      many: 'stalled downloads',
      href: activity + '?severity=attention',
    },
    {
      id: 'stuck' as const,
      count: counts?.stuckImporting ?? 0,
      one: 'stuck import',
      many: 'stuck imports',
      href: activity + '/importing?severity=attention',
    },
    {
      id: 'unreachable' as const,
      count: unreachable.length,
      one: 'unreachable download client',
      many: 'unreachable download clients',
      href: '#/tools/download-clients',
      detail: unreachable.map((client) => client.name).join(', '),
    },
  ]
}
