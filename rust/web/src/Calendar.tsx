import { StreamingBadges } from './StreamingBadges'
import { useState, useRef, useEffect, type KeyboardEvent } from 'react'
import { useQuery } from '@tanstack/react-query'
import {
  BookOpen,
  CalendarDays,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Disc3,
  Download,
  Film,
  List,
  Tv,
} from 'lucide-react'
import type { Api } from './api'
import type { Section } from './types'
import './calendar.css'

const kinds = {
  movie: { icon: Film, label: 'Movie' },
  episode: { icon: Tv, label: 'TV' },
  album: { icon: Disc3, label: 'Album' },
  book: { icon: BookOpen, label: 'Book' },
}
type Release = {
  uid: string
  id: string
  section: Section
  mediaType: keyof typeof kinds
  title: string
  description?: string
  tmdbId?: string
  art?: string
  startDate: string
  hasFile: boolean
}
type Props = { request: Api; open: (section: Section, id: string) => void }

// Calendar dates are local days. Avoid UTC conversion near midnight and across DST.
function key(date: Date) {
  return [
    date.getFullYear(),
    String(date.getMonth() + 1).padStart(2, '0'),
    String(date.getDate()).padStart(2, '0'),
  ].join('-')
}
function fullDate(day: string) {
  return new Date(day + 'T12:00:00').toLocaleDateString(undefined, {
    weekday: 'long',
    month: 'long',
    day: 'numeric',
  })
}

function ReleaseRow({ item, open, request }: { item: Release } & Props) {
  const [failed, setFailed] = useState(false)
  const { icon: Icon, label } = kinds[item.mediaType]
  return (
    <button className="release-row" onClick={() => open(item.section, item.id)}>
      <span className="release-art" data-kind={item.mediaType}>
        {item.art && !failed ? (
          <img
            src={item.art}
            loading="lazy"
            referrerPolicy="no-referrer"
            alt=""
            onError={() => setFailed(true)}
            onLoad={(e) => {
              if (e.currentTarget.naturalWidth <= 2) setFailed(true)
            }}
          />
        ) : (
          <Icon />
        )}
      </span>
      <span className="release-info">
        <small>
          <Icon />
          {label}
          {item.hasFile && (
            <span>
              <CheckCircle2 /> On disk
            </span>
          )}
        </small>
        <strong>{item.title}</strong>
        {item.description && <span>{item.description}</span>}
      </span>
      {item.tmdbId && (
        <StreamingBadges
          request={request}
          kind={item.section === 'movies' ? 'movie' : 'tv'}
          title={item.title}
          id={String(item.tmdbId)}
        />
      )}
      <ChevronRight />
    </button>
  )
}

export default function Calendar({ request, open }: Props) {
  const [month, setMonth] = useState(() => new Date())
  const [all, setAll] = useState(false)
  const [list, setList] = useState(false)
  const [selected, select] = useState('')
  const details = useRef<HTMLElement>(null)
  const today = key(new Date())
  const date = (day: number) => new Date(month.getFullYear(), month.getMonth(), day)
  const start = key(date(1))
  const end = key(new Date(month.getFullYear(), month.getMonth() + 1, 0))
  const offset = (date(1).getDay() + 6) % 7
  const days = Array.from({ length: 42 }, (_, i) => date(i + 1 - offset))
  const range = (start: string, end: string) =>
    new URLSearchParams({ start, end, unmonitored: String(all) }).toString()
  const query = range(key(days[0]), key(days[days.length - 1]))
  const result = useQuery({
    queryKey: ['calendar', query],
    queryFn: ({ signal }) => request<Release[]>('calendar?' + query, undefined, signal),
  })
  useEffect(() => {
    // Reveal the first item without jumping past the selected day on busy dates.
    if (!list && selected && !result.isPending) {
      const first = details.current?.querySelector('.release-row, p')
      first?.scrollIntoView({ block: 'nearest' })
    }
  }, [selected, list, result.isPending])
  const byDay = new Map<string, Release[]>()
  for (const item of result.data ?? []) {
    const day = item.startDate
    if (!byDay.has(day)) byDay.set(day, [])
    byDay.get(day)!.push(item)
  }
  const visibleDays = list
    ? [...byDay.keys()].filter((day) => day >= start && day <= end)
    : selected
      ? [selected]
      : []
  const hasReleases = [...byDay.keys()].some((day) => day >= start && day <= end)
  function move(direction: number) {
    setMonth(new Date(month.getFullYear(), month.getMonth() + direction, 1))
    select('')
  }
  function focusDay(event: KeyboardEvent<HTMLButtonElement>, i: number) {
    const steps: Record<string, number> = {
      ArrowLeft: -1,
      ArrowRight: 1,
      ArrowUp: -7,
      ArrowDown: 7,
    }
    const step = steps[event.key]
    if (!step) return
    event.preventDefault()
    const buttons = event.currentTarget.parentElement?.querySelectorAll('button')
    buttons?.[i + step]?.focus()
  }

  return (
    <section className="releases" aria-label="Release calendar">
      <div className="release-toolbar">
        <div>
          <button className="icon" aria-label="Previous month" onClick={() => move(-1)}>
            <ChevronLeft />
          </button>
          <button
            onClick={() => {
              setMonth(new Date())
              select(today)
              setList(false)
            }}
          >
            Today
          </button>
          <button className="icon" aria-label="Next month" onClick={() => move(1)}>
            <ChevronRight />
          </button>
          <h2 aria-live="polite">
            {month.toLocaleDateString(undefined, { month: 'long', year: 'numeric' })}
          </h2>
        </div>
        <div>
          <label>
            <input type="checkbox" checked={all} onChange={(e) => setAll(e.target.checked)} />
            Include unrequested
          </label>
          <a href={'/api/v1/calendar.ics?' + range(start, end)} download title="Export this month">
            <Download /> iCal
          </a>
          <div className="toggle" role="group" aria-label="Calendar view">
            <button
              className="icon"
              aria-label="Month view"
              title="Month view"
              aria-pressed={!list}
              onClick={() => setList(false)}
            >
              <CalendarDays />
            </button>
            <button
              className="icon"
              aria-label="Agenda view"
              title="Agenda view"
              aria-pressed={list}
              onClick={() => setList(true)}
            >
              <List />
            </button>
          </div>
        </div>
      </div>
      {!list && (
        <>
          <div className="release-key">
            {Object.values(kinds).map(({ icon: Icon, label }) => (
              <span key={label}>
                <Icon />
                {label}
              </span>
            ))}
            <span>
              <CheckCircle2 className="release-owned" /> On disk
            </span>
          </div>
          <div className="release-grid" aria-busy={result.isPending}>
            {days.slice(0, 7).map((day) => (
              <span key={key(day)}>{day.toLocaleDateString(undefined, { weekday: 'short' })}</span>
            ))}
            {days.map((date, i) => {
              const day = key(date)
              const items = byDay.get(day) ?? []
              return (
                <button
                  key={day}
                  aria-pressed={selected === day}
                  aria-current={day === today ? 'date' : undefined}
                  aria-label={
                    fullDate(day) +
                    ', ' +
                    items.length +
                    (items.length === 1 ? ' release' : ' releases')
                  }
                  data-outside={day < start || day > end}
                  tabIndex={
                    day === (selected || (today >= start && today <= end ? today : start)) ? 0 : -1
                  }
                  onKeyDown={(e) => focusDay(e, i)}
                  onClick={() => select(day === selected ? '' : day)}
                >
                  <time dateTime={day}>{date.getDate()}</time>
                  {items.slice(0, 3).map((item) => {
                    const Icon = item.hasFile ? CheckCircle2 : kinds[item.mediaType].icon
                    return (
                      <span className="release-entry" key={item.uid} title={item.title}>
                        <Icon className={item.hasFile ? 'release-owned' : ''} />
                        <span>{item.title}</span>
                      </span>
                    )
                  })}
                  {items.length > 3 && <small>+{items.length - 3} more</small>}
                  {!!items.length && (
                    <span
                      className="release-count"
                      data-owned={items.every((item) => item.hasFile)}
                    >
                      {items.length}
                    </span>
                  )}
                </button>
              )
            })}
          </div>
        </>
      )}
      {result.isLoading && <p role="status">Loading dates…</p>}
      {result.error && (
        <p role="alert">
          {result.error.message} <button onClick={() => void result.refetch()}>Retry</button>
        </p>
      )}
      {result.data && !hasReleases && !visibleDays.length && (
        <p>No {all ? '' : 'requested '}releases this month.</p>
      )}
      {result.data &&
        visibleDays.map((day) => (
          <section key={day} className="release-day" ref={list ? undefined : details}>
            <h3>{fullDate(day)}</h3>
            {byDay
              .get(day)
              ?.map((item) => (
                <ReleaseRow key={item.uid} request={request} item={item} open={open} />
              )) ?? <p>No {all ? '' : 'requested '}releases this day.</p>}
          </section>
        ))}
    </section>
  )
}
