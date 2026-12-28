import type { DetailRow, LibraryItem, Section } from './types'
import { distance } from './releaseDay.ts'

/** GET /user/watched. Shows count regular episodes on disk. */
export type WatchedLibrary = {
  movies: { id: string; watchedAt: string }[]
  shows: { id: string; watched: number; available: number }[]
}
type Position = { kind: string; itemId?: string | null; start: number; duration?: number | null }

export type WatchState = { watched?: boolean; progress?: number; label?: string }

/** Tile state per title. A movie shows its resume position, a show how much has been seen. */
export function watchStates(
  section: Section,
  library?: WatchedLibrary,
  positions: Position[] = []
) {
  const states = new Map<string, WatchState>()
  if (section === 'movies') {
    for (const { id } of library?.movies ?? []) states.set(id, { watched: true })
    for (const p of positions) {
      if (p.kind !== 'movie' || !p.itemId || !p.duration || p.start <= 0) continue
      const progress = Math.min(1, p.start / p.duration)
      const label = Math.round(progress * 100) + '% played'
      states.set(p.itemId, { ...states.get(p.itemId), progress, label })
    }
  }
  if (section === 'tvshows')
    for (const { id, watched, available } of library?.shows ?? []) {
      if (!available || !watched) continue
      states.set(
        id,
        watched >= available
          ? { watched: true }
          : {
              progress: watched / available,
              label: watched + ' of ' + available + ' episodes watched',
            }
      )
    }
  return states
}

/** On disk and not finished yet. A title without a file cannot be watched. */
export function unwatched(item: LibraryItem, state?: WatchState) {
  return item.hasFile && !state?.watched
}

/** Everything a season mark covers. Without a file, an episode must have aired. */
export function markable(rows: DetailRow[]) {
  return rows.filter((row) => row.episodeId && (row.available || distance(row.airDate) <= 0))
}

/**
 * The episode to put forward on a show. Once a viewer has started, the first
 * unwatched episode on disk after the one they saw last comes before the next
 * air date. Gaps before it stay out: earlier seasons were often seen elsewhere.
 */
export function nextUp(rows: DetailRow[], watched?: ReadonlyMap<string, string>) {
  const upcoming = rows
    .filter((r) => r.seasonNumber && distance(r.airDate) >= 0 && !r.available)
    .sort((a, b) => distance(a.airDate) - distance(b.airDate))[0]
  const ordered = rows
    .filter((r) => r.seasonNumber && r.episodeId)
    .sort(
      (a, b) => a.seasonNumber! - b.seasonNumber! || (a.episodeNumber ?? 0) - (b.episodeNumber ?? 0)
    )
  let last = -1
  let latest = -Infinity
  ordered.forEach((row, index) => {
    const at = Date.parse(watched?.get(row.episodeId!) ?? '')
    // Episodes marked together share a date, so the furthest one counts.
    if (at >= latest) [last, latest] = [index, at]
  })
  const ready =
    watched && ordered.slice(last + 1).find((r) => r.available && !watched.has(r.episodeId!))
  return last >= 0 && ready
    ? { row: ready, ready: true }
    : upcoming
      ? { row: upcoming, ready: false }
      : ready && { row: ready, ready: true }
}
