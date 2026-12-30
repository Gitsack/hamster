import { formatDate } from './formatDate.ts'

function distance(date?: string | null) {
  const d = new Date()
  const day = Date.UTC(d.getFullYear(), d.getMonth(), d.getDate())
  return (Date.parse(date?.slice(0, 10) ?? '') - day) / 86400000
}

/**
 * Days until an episode airs, on the server's date. NaN without an air date.
 * The browser's own date only fills in when the server sent no count.
 */
export function daysUntilAired(row: { airDate?: string | null; daysUntil?: number | null }) {
  return row.daysUntil ?? distance(row.airDate)
}

/**
 * An episode has a date but no airtime, so on its day it may or may not be out yet.
 * That holds for the whole server day, unless a file or a download shows otherwise.
 */
export function airsToday(row: {
  airDate?: string | null
  daysUntil?: number | null
  available?: boolean
  downloading?: boolean
}) {
  return !row.available && !row.downloading && daysUntilAired(row) === 0
}

/** When an upcoming film is due. Some only have a year. */
export function releaseLabel(item: { releaseDate?: string | null; year?: number | null }) {
  return formatDate(item.releaseDate?.slice(0, 10)) || String(item.year ?? '')
}

/** Films and episodes bring `days` from the server, which also decides what is upcoming. */
export function countdown(date?: string | null, days?: number | null) {
  days ??= distance(date)
  if (days === 0) return 'Today'
  if (days === 1) return 'Tomorrow'
  if (days > 30) return formatDate(date!.slice(0, 10))
  if (days > 1) return 'In ' + days + ' days'
}
