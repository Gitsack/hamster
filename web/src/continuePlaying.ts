import type { Position } from './Player'

/** GET /user/next. An episode to start, after the one its show was left at. */
export type NextEpisode = Position & { itemId: string }
export type RowEntry = Position & { next?: boolean }

/**
 * One entry per show, latest activity first. An unfinished episode comes before
 * the next one. The server lists positions newest first and leaves out hidden
 * shows from the next episodes.
 */
export function continueRow(positions: Position[], next: NextEpisode[] = []): RowEntry[] {
  const watched = new Map(next.map((e) => [e.itemId, Date.parse(e.at)]))
  const started = new Set<string>()
  const active = (e: RowEntry) =>
    Math.max(Date.parse(e.at), (e.kind === 'episode' && watched.get(e.itemId ?? '')) || 0)
  const resumed = positions.filter((p) => {
    if (p.hidden) return false
    if (p.kind !== 'episode' || !p.itemId) return true
    if (started.has(p.itemId)) return false
    started.add(p.itemId)
    return true
  })
  return [
    ...resumed,
    ...next.filter((e) => !e.hidden && !started.has(e.itemId)).map((e) => ({ ...e, next: true })),
  ].sort((a, b) => active(b) - active(a))
}

/** "1 h 5 min", rounded up so that something unfinished never shows zero. */
export function minutes(seconds: number) {
  const whole = Math.max(1, Math.ceil(seconds / 60))
  const hours = Math.floor(whole / 60)
  return [hours && hours + ' h', whole % 60 && (whole % 60) + ' min'].filter(Boolean).join(' ')
}
