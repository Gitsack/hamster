export function distance(date?: string | null) {
  const d = new Date()
  const day = Date.UTC(d.getFullYear(), d.getMonth(), d.getDate())
  return (Date.parse(date?.slice(0, 10) ?? '') - day) / 86400000
}

export function countdown(date?: string | null) {
  const days = distance(date)
  if (days === 0) return 'Today'
  if (days === 1) return 'Tomorrow'
  if (days > 30)
    return new Date(date!.slice(0, 10) + 'T12:00:00').toLocaleDateString(undefined, {
      day: 'numeric',
      month: 'short',
      year: 'numeric',
    })
  if (days > 1) return 'In ' + days + ' days'
}
