import { formatDate } from './formatDate.ts'

export function distance(date?: string | null) {
  const d = new Date()
  const day = Date.UTC(d.getFullYear(), d.getMonth(), d.getDate())
  return (Date.parse(date?.slice(0, 10) ?? '') - day) / 86400000
}

/** When an upcoming film is due. Some only have a year. */
export function releaseLabel(item: { releaseDate?: string | null; year?: number | null }) {
  return formatDate(item.releaseDate?.slice(0, 10)) || String(item.year ?? '')
}

/** Films and calendar episodes bring `days` from the server, which also decides what is upcoming. */
export function countdown(date?: string | null, days?: number | null) {
  days ??= distance(date)
  if (days === 0) return 'Today'
  if (days === 1) return 'Tomorrow'
  if (days > 30) return formatDate(date!.slice(0, 10))
  if (days > 1) return 'In ' + days + ' days'
}
