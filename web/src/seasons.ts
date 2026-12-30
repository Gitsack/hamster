import type { DetailRow } from './types'
import { airsToday, daysUntilAired } from './releaseDay.ts'

export function seasonName(number: number) {
  return number === 0 ? 'Specials' : 'Season ' + number
}

export function seasonsOf(rows: DetailRow[]) {
  const groups = new Map<number, DetailRow[]>()
  for (const row of rows) {
    const n = row.seasonNumber
    if (n === undefined) continue
    if (!groups.has(n)) groups.set(n, [])
    groups.get(n)!.push(row)
  }
  return [...groups]
    .sort(([a], [b]) => (a || Infinity) - (b || Infinity))
    .map(([number, episodes]) => {
      // A file can still have a request flag or an active replacement. Count it once.
      let owned = 0
      let active = 0
      let pending = 0
      let upcoming = 0
      for (const row of episodes) {
        if (row.available) owned++
        else if (row.downloading) active++
        else if (row.requested) pending++
        else if (daysUntilAired(row) > 0) upcoming++
      }
      const total = episodes.length
      return {
        number,
        episodes,
        total,
        owned,
        active,
        pending,
        upcoming,
        airing: episodes.filter(airsToday).length,
        remaining: total - owned - active - pending,
        requested: episodes.some((row) => row.requested),
        poster: episodes[0].seasonPoster,
        name: seasonName(number),
      }
    })
}
export type Season = ReturnType<typeof seasonsOf>[number]
