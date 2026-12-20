import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ChevronLeft, ChevronRight, Download, Check } from 'lucide-react'
import type { Api } from './api'
import type { Section } from './types'
type Release = {
  uid: string
  id: string
  section: Section
  mediaType: string
  title: string
  startDate: string
  hasFile: boolean
}
export default function Calendar({
  request,
  open,
}: {
  request: Api
  open: (section: Section, id: string) => void
}) {
  const [offset, setOffset] = useState(0)
  const [all, setAll] = useState(false)
  const now = new Date()
  const date = (i: number) =>
    new Date(Date.UTC(now.getFullYear(), now.getMonth() + offset + i, i ? 0 : 1))
  const iso = (i: number) => date(i).toISOString().slice(0, 10)
  const query = new URLSearchParams({
    start: iso(0),
    end: iso(1),
    unmonitored: String(all),
  }).toString()
  const result = useQuery({
    queryKey: ['calendar', query],
    queryFn: ({ signal }) => request<Release[]>('calendar?' + query, undefined, signal),
  })
  return (
    <>
      <div className="calendar-filter">
        <button className="icon" aria-label="Previous month" onClick={() => setOffset(offset - 1)}>
          <ChevronLeft />
        </button>
        <button onClick={() => setOffset(0)} title="Current month">
          {date(0).toLocaleDateString(undefined, {
            month: 'long',
            year: 'numeric',
            timeZone: 'UTC',
          })}
        </button>
        <button className="icon" aria-label="Next month" onClick={() => setOffset(offset + 1)}>
          <ChevronRight />
        </button>
        <label>
          <input type="checkbox" checked={all} onChange={(e) => setAll(e.target.checked)} />
          Include unrequested
        </label>
        <a href={'/api/v1/calendar.ics?' + query} download>
          <Download /> Export calendar
        </a>
      </div>
      {result.isLoading && <p role="status">Loading dates…</p>}
      {result.error && <p role="alert">{result.error.message}</p>}
      {result.data?.length === 0 && <p>No {all ? '' : 'requested '}releases this month.</p>}
      {result.data?.map((e) => (
        <button className="calendar-row" key={e.uid} onClick={() => open(e.section, e.id)}>
          <time>
            {new Date(e.startDate + 'T00:00:00').toLocaleDateString(undefined, {
              month: 'short',
              day: 'numeric',
            })}
          </time>
          <strong>{e.title}</strong>
          <small>{e.mediaType}</small>
          {e.hasFile && <Check aria-label="Available" />}
        </button>
      ))}
    </>
  )
}
