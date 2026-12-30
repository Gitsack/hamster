import { CoverPreview } from './TrailerButton'
import {
  key,
  monthGrid,
  calendarMatches,
  releaseStatus,
  outToday,
  type Availability,
  type Status,
} from './calendarDates'
import { airsToday } from './releaseDay'
import { preference } from './preferences'
import { StreamingBadges } from './StreamingBadges'
import { useState, useRef, useEffect, useId, type KeyboardEvent } from 'react'
import { useQuery } from '@tanstack/react-query'
import {
  BookOpen,
  CalendarDays,
  CheckCircle2,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  CircleAlert,
  CircleDashed,
  Clock,
  Disc3,
  Download,
  Film,
  List,
  Tv,
} from 'lucide-react'
import type { Api } from './api'
import type { Section, User } from './types'
import './calendar.css'
import { artworkBox, artworkUrl } from './artwork'

const kinds = {
  movie: { icon: Film, label: 'Movie' },
  episode: { icon: Tv, label: 'TV' },
  album: { icon: Disc3, label: 'Album' },
  book: { icon: BookOpen, label: 'Book' },
}
const statuses: Record<Status, { icon: typeof Film; label: string }> = {
  owned: { icon: CheckCircle2, label: 'On disk' },
  downloading: { icon: Download, label: 'Downloading' },
  missing: { icon: CircleAlert, label: 'Missing' },
  upcoming: { icon: Clock, label: 'Upcoming' },
  unrequested: { icon: CircleDashed, label: 'Not requested' },
}
const statusOrder = Object.keys(statuses) as Status[]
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
  requested: boolean
  downloading: boolean
  /** Only sent for films and episodes. */
  upcoming?: boolean | null
  daysUntil?: number | null
}
type Props = { request: Api; open: (section: Section, id: string) => void }

/** What is known on the day itself: a film is out, an episode has no airtime to go by. */
function dueToday(item: Release) {
  if (outToday(item)) return 'Out today'
  const airs = { ...item, airDate: item.startDate, available: item.hasFile }
  if (item.mediaType === 'episode' && airsToday(airs)) return 'Airs today'
}

function statusText(status: Status, due?: string) {
  const { label } = statuses[status]
  return due === 'Airs today' ? due : due ? label + ' · ' + due : label
}

function StatusLabel({ status, due }: { status: Status; due?: string }) {
  const { icon: Icon } = statuses[status]
  return (
    <span className="release-status" data-status={status}>
      <Icon /> {statusText(status, due)}
    </span>
  )
}

function fullDate(day: string) {
  return new Date(day + 'T12:00:00').toLocaleDateString(undefined, {
    weekday: 'long',
    month: 'long',
    day: 'numeric',
  })
}

function ReleaseArt({ item }: { item: Release }) {
  const [failed, setFailed] = useState(false)
  const Icon = kinds[item.mediaType].icon
  const src = artworkUrl(item.art, 'thumb')
  const box = item.mediaType === 'album' ? artworkBox.square : artworkBox.poster
  return (
    <span className="release-art" data-kind={item.mediaType}>
      {src && !failed ? (
        <img
          src={src}
          width={box.width}
          height={box.height}
          loading="lazy"
          decoding="async"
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
  )
}

function ReleaseRow({ item, today, open, request }: { item: Release; today: string } & Props) {
  const { icon: Icon, label } = kinds[item.mediaType]
  const show = () => open(item.section, item.id)
  return (
    <div className="calendar-item">
      <button className="release-row" onClick={show}>
        <ReleaseArt item={item} />
        <span className="release-info">
          <small>
            <Icon />
            {label}
            <StatusLabel status={releaseStatus(item, today)} due={dueToday(item)} />
          </small>
          <strong>{item.title}</strong>
          {item.description && <span>{item.description}</span>}
          {item.tmdbId && (
            <StreamingBadges
              request={request}
              kind={item.section === 'movies' ? 'movie' : 'tv'}
              title={item.title}
              id={String(item.tmdbId)}
            />
          )}
        </span>
        <ChevronRight />
      </button>
      {item.tmdbId && (item.section === 'movies' || item.section === 'tvshows') && (
        <CoverPreview
          request={request}
          section={item.section}
          id={String(item.tmdbId)}
          title={item.title}
          openDetails={show}
        />
      )}
    </div>
  )
}

export default function Calendar({ request, open, user }: Props & { user: User }) {
  // Browser Back from a library detail should restore this calendar entry.
  const saved = history.state?.calendar
  const [month, setMonth] = useState<Date>(() => saved?.month ?? new Date())
  const setting = 'hamster.calendar.requested.' + user.id
  const [requestedOnly, setRequestedOnly] = useState<boolean>(
    () => saved?.requestedOnly ?? preference(setting) === '1'
  )
  const [list, setList] = useState<boolean>(saved?.list ?? false)
  const [selected, select] = useState<string>(saved?.selected ?? '')
  const [kind, setKind] = useState<string>(saved?.kind ?? '')
  const [availability, setAvailability] = useState<Availability>(saved?.availability ?? 'all')
  const [tipHidden, hideTip] = useState(false)
  const tips = useId()
  const details = useRef<HTMLElement>(null)
  const today = key(new Date())
  const { days, start, end } = monthGrid(month)
  const showDetails: Props['open'] = (section, id) => {
    history.replaceState(
      { ...history.state, calendar: { month, requestedOnly, list, selected, kind, availability } },
      ''
    )
    open(section, id)
  }
  const range = (start: string, end: string) =>
    new URLSearchParams({ start, end, unmonitored: String(!requestedOnly) }).toString()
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
  const { byDay, dates, count } = calendarMatches(result.data ?? [], kind, availability, start, end)
  const active = selected || dates.find((day) => day >= today) || dates.at(-1)
  const visibleDays = list ? dates : active ? [active] : []
  const previous = active && dates.filter((day) => day < active).at(-1)
  const next = active && dates.find((day) => day > active)
  function clear() {
    setKind('')
    setAvailability('all')
    select('')
  }
  function move(direction: number) {
    setMonth(new Date(month.getFullYear(), month.getMonth() + direction, 1))
    select('')
  }
  function focusDay(event: KeyboardEvent<HTMLButtonElement>, i: number) {
    if (event.key === 'Escape') hideTip(true)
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
            <label className="calendar-jump">
              {month.toLocaleDateString(undefined, { month: 'long', year: 'numeric' })}{' '}
              <ChevronDown />
              <select
                aria-label="Jump to month"
                value="0"
                onChange={(event) => move(Number(event.target.value))}
              >
                {Array.from({ length: 25 }, (_, index) => index - 12).map((delta) => (
                  <option value={delta} key={delta}>
                    {new Date(month.getFullYear(), month.getMonth() + delta, 1).toLocaleDateString(
                      undefined,
                      { month: 'long', year: 'numeric' }
                    )}
                  </option>
                ))}
              </select>
            </label>
          </h2>
        </div>
        <div>
          <label>
            <input
              type="checkbox"
              checked={requestedOnly}
              onChange={(e) => {
                setRequestedOnly(e.target.checked)
                preference(setting, e.target.checked ? '1' : '0')
                select('')
              }}
            />
            Only requested
          </label>
          <a
            href={'/api/v1/calendar.ics?' + range(start, end)}
            download
            title="Export the whole month, ignoring media and file filters"
          >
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
      <div className="calendar-controls">
        <div className="subtabs" role="group" aria-label="Media type">
          <button
            aria-pressed={!kind}
            onClick={() => {
              setKind('')
              select('')
            }}
          >
            All
          </button>
          {Object.entries(kinds).map(([type, { icon: Icon, label }]) => (
            <button
              key={type}
              aria-pressed={kind === type}
              onClick={() => {
                setKind(type)
                select('')
              }}
            >
              <Icon />
              {label}
            </button>
          ))}
        </div>
        <select
          aria-label="File status"
          value={availability}
          onChange={(event) => {
            setAvailability(event.target.value as Availability)
            select('')
          }}
        >
          <option value="all">All statuses</option>
          <option value="missing">Not on disk</option>
          <option value="owned">On disk</option>
        </select>
        {result.data && (
          <span role="status">
            {count} {count === 1 ? 'release' : 'releases'} this month
          </span>
        )}
      </div>
      {!list && (
        <ul className="calendar-legend" aria-label="Status legend">
          {statusOrder.map((status) => (
            <li key={status}>
              <StatusLabel status={status} />
            </li>
          ))}
        </ul>
      )}
      <div className={list ? 'calendar-agenda' : 'calendar-month'}>
        {!list && (
          <div className="release-grid" aria-busy={result.isPending}>
            {days.slice(0, 7).map((day) => (
              <span key={key(day)}>{day.toLocaleDateString(undefined, { weekday: 'short' })}</span>
            ))}
            {days.map((date, i) => {
              const day = key(date)
              const items = (byDay.get(day) ?? []).map((item) => ({
                ...item,
                status: releaseStatus(item, today),
                due: dueToday(item),
              }))
              const present = statusOrder.filter((s) => items.some((item) => item.status === s))
              const tip = items.length ? tips + day : undefined
              return (
                <button
                  key={day}
                  aria-pressed={active === day}
                  aria-current={day === today ? 'date' : undefined}
                  aria-label={
                    fullDate(day) +
                    ', ' +
                    items.length +
                    (items.length === 1 ? ' release' : ' releases')
                  }
                  aria-describedby={tip}
                  data-outside={day < start || day > end}
                  tabIndex={
                    day === (active || (today >= start && today <= end ? today : start)) ? 0 : -1
                  }
                  onKeyDown={(e) => focusDay(e, i)}
                  onFocus={() => hideTip(false)}
                  onClick={() => select(day)}
                >
                  <time dateTime={day}>{date.getDate()}</time>
                  {items.slice(0, 3).map((item, index) => {
                    const { icon: Icon } = statuses[item.status]
                    return (
                      <span
                        className="release-entry"
                        key={item.uid}
                        data-status={item.status}
                        title={item.title + ' · ' + statusText(item.status, item.due)}
                      >
                        {index === 0 && item.art && <ReleaseArt item={item} />}
                        <Icon />
                        <span>{item.title}</span>
                      </span>
                    )
                  })}
                  {items.length > 3 && <small>+{items.length - 3} more</small>}
                  {!!items.length && (
                    <span className="release-count">
                      {items.length}
                      <span>
                        {present.map((status) => {
                          const Icon = statuses[status].icon
                          return <Icon key={status} data-status={status} />
                        })}
                      </span>
                    </span>
                  )}
                  {tip && (
                    // Keyboard users get what a pointer gets from the chip titles.
                    <span className="release-tip" role="tooltip" id={tip} hidden={tipHidden}>
                      {items.map((item) => (
                        <span key={item.uid}>
                          <span>{item.title}</span> <StatusLabel status={item.status} due={item.due} />
                        </span>
                      ))}
                    </span>
                  )}
                </button>
              )
            })}
          </div>
        )}
        <div className="calendar-inspector">
          {result.isLoading && <p role="status">Loading dates…</p>}
          {result.error && (
            <p role="alert">
              {result.error.message} <button onClick={() => void result.refetch()}>Retry</button>
            </p>
          )}
          {result.data &&
            !dates.length &&
            (kind || availability !== 'all' ? (
              <p>
                No matching releases this month. <button onClick={clear}>Clear filters</button>
              </p>
            ) : (
              <div className="calendar-empty">
                <p>
                  No {requestedOnly ? 'requested ' : ''}releases this month. Release dates for{' '}
                  {requestedOnly ? 'titles you request' : 'titles in your library'} appear here.
                </p>
                <a className="empty-action" href="#/tools/discover">
                  Find something to {requestedOnly ? 'request' : 'add'}
                </a>
              </div>
            ))}
          {result.data &&
            visibleDays.map((day) => (
              <section
                key={list ? day : 'selection'}
                className="release-day"
                ref={list ? undefined : details}
              >
                <div className="calendar-day-title">
                  <h3 aria-live={list ? undefined : 'polite'}>{fullDate(day)}</h3>
                  {!list && dates.length > 0 && (
                    <>
                      <button
                        className="icon"
                        aria-label="Previous release day"
                        title="Previous release day"
                        aria-disabled={!previous}
                        onClick={() => previous && select(previous)}
                      >
                        <ChevronLeft />
                      </button>
                      <button
                        className="icon"
                        aria-label="Next release day"
                        title="Next release day"
                        aria-disabled={!next}
                        onClick={() => next && select(next)}
                      >
                        <ChevronRight />
                      </button>
                    </>
                  )}
                </div>
                {byDay
                  .get(day)
                  ?.map((item) => (
                    <ReleaseRow
                      key={item.uid}
                      request={request}
                      item={item}
                      today={today}
                      open={showDetails}
                    />
                  )) ??
                  (dates.length > 0 && (
                    <p>
                      {kind || availability !== 'all'
                        ? 'No matching releases on this day.'
                        : 'No releases on this day.'}
                    </p>
                  ))}
              </section>
            ))}
        </div>
      </div>
    </section>
  )
}
