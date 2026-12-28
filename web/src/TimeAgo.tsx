import { formatDate } from './formatDate'

/** A relative time that keeps the exact one within reach. */
export function TimeAgo({ date }: { date: string | number }) {
  return (
    <time dateTime={new Date(date).toISOString()} title={formatDate(date, 'long')}>
      {formatDate(date, 'relative')}
    </time>
  )
}
