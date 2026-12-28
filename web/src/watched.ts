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

/** Everything a season mark covers. Episodes that have not aired stay out. */
export function markable(rows: DetailRow[]) {
  return rows.filter((row) => row.episodeId && (row.available || !(distance(row.airDate) > 0)))
}

/**
 * The episode to put forward on a show. Once a viewer has started, the first
 * unwatched episode on disk comes before the next air date.
 */
export function nextUp(rows: DetailRow[], watched?: ReadonlySet<string>) {
  const upcoming = rows
    .filter((r) => r.seasonNumber && distance(r.airDate) >= 0 && !r.available)
    .sort((a, b) => distance(a.airDate) - distance(b.airDate))[0]
  const ready =
    watched &&
    rows
      .filter((r) => r.seasonNumber && r.available && r.episodeId && !watched.has(r.episodeId))
      .sort(
        (a, b) =>
          a.seasonNumber! - b.seasonNumber! || (a.episodeNumber ?? 0) - (b.episodeNumber ?? 0)
      )[0]
  const started = rows.some((r) => r.episodeId && watched?.has(r.episodeId))
  return started && ready
    ? { row: ready, ready: true }
    : upcoming
      ? { row: upcoming, ready: false }
      : ready && { row: ready, ready: true }
}
