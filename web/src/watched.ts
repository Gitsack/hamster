import type { DetailRow, LibraryItem, Section } from './types'
import { daysUntilAired } from './releaseDay.ts'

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

/**
 * Everything a season mark covers: files, and episodes from before today. One due today without
 * a file may not have aired yet, and a mark would keep it out of Next up once it arrives.
 */
export function markable(rows: DetailRow[]) {
  return rows.filter((row) => row.episodeId && (row.available || daysUntilAired(row) < 0))
}

/** What the season button changes, which it leaves alone, and which it clears without a file. */
export function seasonMark(rows: DetailRow[], seen: (row: DetailRow) => boolean) {
  const marks = markable(rows)
  const watched = marks.length > 0 && marks.every(seen)
  const others = rows.filter((row) => row.episodeId && !marks.includes(row))
  return {
    watched,
    // Clearing a season also clears episodes marked in another way.
    rows: watched ? rows.filter(seen) : marks,
    skipped: others.filter((row) => !seen(row)),
    early: watched ? others.filter(seen) : [],
  }
}

const byNumber = (a: DetailRow, b: DetailRow) =>
  a.seasonNumber! - b.seasonNumber! || (a.episodeNumber ?? 0) - (b.episodeNumber ?? 0)

/** The next regular episode with an air date ahead and no file yet. */
export function upcoming(rows: DetailRow[]) {
  return rows
    .filter((r) => r.seasonNumber && daysUntilAired(r) >= 0 && !r.available)
    .sort((a, b) => daysUntilAired(a) - daysUntilAired(b))[0]
}

/** Regular episodes in order, without the specials. */
export function regular(rows: DetailRow[]) {
  return rows.filter((r) => r.seasonNumber && r.episodeId).sort(byNumber)
}

/** The regular episode a viewer saw last, which is their place in the show. */
export function lastSeen(rows: DetailRow[], watched: ReadonlyMap<string, string>) {
  let last: DetailRow | undefined
  let latest = -Infinity
  for (const row of regular(rows)) {
    const at = Date.parse(watched.get(row.episodeId!) ?? '')
    // Episodes marked together share a date, so the furthest one counts.
    if (at >= latest) [last, latest] = [row, at]
  }
  return last
}
