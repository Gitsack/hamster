const day = { day: 'numeric', month: 'short', year: 'numeric' } as const
const time = { hour: 'numeric', minute: '2-digit' } as const

/**
 * The one way to print a date.
 * - short: Mar 2, 2021
 * - long: Mar 2, 2021, 2:05 PM
 * - relative: 5m ago, then the short date after a week
 *
 * A YYYY-MM-DD value is a calendar day. It has no time and never shifts with the time zone.
 */
export function formatDate(
  value: string | number | null | undefined,
  style: 'short' | 'long' | 'relative' = 'short'
) {
  if (value == null || value === '') return ''
  const calendarDay = typeof value === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(value)
  const date = new Date(calendarDay ? value + 'T12:00:00' : value)
  if (Number.isNaN(date.getTime())) return ''
  if (style === 'long' && !calendarDay) return date.toLocaleString(undefined, { ...day, ...time })
  if (style === 'relative' && !calendarDay) {
    const minutes = Math.floor((Date.now() - date.getTime()) / 60000)
    // A clock a few seconds ahead of ours is not a date in the future.
    if (minutes >= -1 && minutes < 1) return 'just now'
    if (minutes > 0 && minutes < 60) return minutes + 'm ago'
    if (minutes > 0 && minutes < 1440) return Math.floor(minutes / 60) + 'h ago'
    if (minutes > 0 && minutes < 10080) return Math.floor(minutes / 1440) + 'd ago'
  }
  return date.toLocaleDateString(undefined, day)
}
