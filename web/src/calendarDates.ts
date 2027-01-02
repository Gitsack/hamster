// Treat API dates as local calendar days. Never turn a YYYY-MM-DD into UTC.
export function key(date: Date) {
  return [
    date.getFullYear(),
    String(date.getMonth() + 1).padStart(2, '0'),
    String(date.getDate()).padStart(2, '0'),
  ].join('-')
}

export function monthGrid(month: Date) {
  const date = (day: number) => new Date(month.getFullYear(), month.getMonth(), day)
  const offset = (date(1).getDay() + 6) % 7
  const last = new Date(month.getFullYear(), month.getMonth() + 1, 0)
  const length = Math.ceil((offset + last.getDate()) / 7) * 7
  return {
    start: key(date(1)),
    end: key(last),
    days: Array.from({ length }, (_, i) => date(i + 1 - offset)),
  }
}

export type Availability = 'all' | 'owned' | 'missing'

export function calendarMatches<
  T extends { mediaType: string; hasFile: boolean; startDate: string },
>(items: T[], kind: string, availability: Availability, start: string, end: string) {
  const byDay = new Map<string, T[]>()
  let count = 0
  for (const item of items) {
    if (kind && kind !== item.mediaType) continue
    if (availability !== 'all' && item.hasFile !== (availability === 'owned')) continue
    const day = item.startDate
    if (!byDay.has(day)) byDay.set(day, [])
    byDay.get(day)!.push(item)
    if (day >= start && day <= end) count++
  }
  const dates = [...byDay.keys()].filter((day) => day >= start && day <= end).sort()
  return { byDay, dates, count }
}

export type Status = 'owned' | 'downloading' | 'missing' | 'upcoming' | 'unrequested'

// Dates have no time, so a release due today is still upcoming rather than overdue.
export function releaseStatus(
  item: { startDate: string; hasFile: boolean; downloading?: boolean; requested?: boolean },
  today: string
): Status {
  if (item.downloading) return 'downloading'
  if (item.hasFile) return 'owned'
  if (item.startDate >= today) return 'upcoming'
  return item.requested ? 'missing' : 'unrequested'
}

/**
 * The calendar feed names an episode "Show - S01E02 - Title" in one string. Split it so a
 * narrow screen can shorten the show without losing which episode it is.
 */
export function episodeName(item: { mediaType: string; title: string }) {
  const parts = item.mediaType === 'episode' && /^(.+) - (S\d+E\d+)(?: - (.*))?$/.exec(item.title)
  if (!parts) return
  return { show: parts[1], episode: [parts[2], parts[3]].filter(Boolean).join(' · ') }
}
