import type { DetailRow } from './types'
import type { Position } from './Player'
import { continueRow, type NextEpisode, type RowEntry } from './continuePlaying.ts'
import { lastSeen, regular } from './watched.ts'

/** What the main button of a show plays, and why. */
export type ShowStart =
  | { state: 'resume' | 'next'; entry: RowEntry }
  | { state: 'new'; row: DetailRow }
  | {
      state: 'done'
      row: DetailRow
      /** The row was watched before. Otherwise it is a gap before the last episode seen. */
      again: boolean
      /** Every episode with a file was watched. */
      all: boolean
      /** The show has regular episodes left to see that have no file. */
      more: boolean
      last?: DetailRow
    }

/**
 * The dashboard's own choice for a show. If the show was removed from there,
 * the one it would make without the removal.
 */
export function showEntry(show: string, positions: Position[], next: NextEpisode[] = []) {
  const mine = positions.filter((p) => p.kind === 'episode' && p.itemId === show)
  const following = next.filter((e) => e.itemId === show)
  const visible = <T extends Position>(list: T[]) => list.map((e) => ({ ...e, hidden: false }))
  return (
    continueRow(mine, following)[0] ?? continueRow(visible(mine), visible(following))[0]
  )
}

/** Undefined when the show has nothing to play. */
export function showStart(
  show: string,
  rows: DetailRow[],
  watched: ReadonlyMap<string, string>,
  positions: Position[],
  next?: NextEpisode[]
): ShowStart | undefined {
  const entry = showEntry(show, positions, next)
  if (entry) return { state: entry.next ? 'next' : 'resume', entry }
  const seen = (row: DetailRow) => !!row.episodeId && watched.has(row.episodeId)
  const episodes = regular(rows)
  const onDisk = episodes.filter((r) => r.media)
  // A show can consist of specials alone.
  const playable = onDisk.length ? onDisk : rows.filter((r) => r.media)
  const first = playable.find((r) => !seen(r))
  const row = first ?? playable[0]
  if (!row) return
  // Specials do not start a show, as on the dashboard.
  if (first && !episodes.some(seen)) return { state: 'new', row }
  return {
    state: 'done',
    row,
    again: !first,
    all: !first,
    more: episodes.some((r) => !r.media && !seen(r)),
    last: lastSeen(rows, watched),
  }
}
