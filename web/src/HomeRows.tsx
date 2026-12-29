import { useState, type ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ArrowUp, ArrowDown, Bell, SlidersHorizontal, ChevronRight } from 'lucide-react'
import { ContinuePlaying } from './Player'
import { formatDate } from './formatDate'
import { countdown } from './releaseDay'
import { DetailStrip } from './DetailStrip'
import { CatalogCover } from './CatalogCover'
import { CoverPreview } from './TrailerButton'
import { Sheet } from './Sheet'
import { isNewRequest } from './requestAlerts'
import { preference } from './preferences'
import type { Context } from './Tools'
import type { Section } from './types'

type Pick = { title: string; id: string; art?: string | null; section: Section; tmdbId?: string }
type Movie = Pick & { runtime?: number; year?: number; fit: boolean; rating?: number }
type Release = Pick & { uid: string; startDate: string; hasFile: boolean }
type Wanted = {
  mediaType: string
  externalId: string
  createdAt: string
  available: boolean
  title?: string
  status: string
}

export function Preview({ item, request }: { item: Pick; request: Context['request'] }) {
  return item.tmdbId && (item.section === 'movies' || item.section === 'tvshows') ? (
    <CoverPreview
      section={item.section}
      title={item.title}
      id={String(item.tmdbId)}
      request={request}
      openDetails={() => (location.hash = '#/' + item.section + '/' + item.id)}
    />
  ) : null
}
function Card({ item, request, note }: { item: Pick; request: Context['request']; note: string }) {
  return (
    <li>
      <a href={'#/' + item.section + '/' + item.id} className={item.section} title={item.title}>
        <CatalogCover src={item.art} section={item.section} />
        <strong>{item.title}</strong>
        <small>{note}</small>
      </a>
      <Preview request={request} item={item} />
    </li>
  )
}

function Tonight({ context: { user, request } }: { context: Context }) {
  const [minutes, limit] = useState('')
  const [genre, choose] = useState('')
  const query = new URLSearchParams()
  if (minutes) query.set('minutes', minutes)
  if (genre) query.set('genre', genre)
  const movies = useQuery({
    // Watching a film takes it off the list, so it refreshes with the watched titles.
    queryKey: ['watched', user.id, 'tonight', minutes, genre],
    queryFn: ({ signal }) => request<Movie[]>('tonight?' + query, undefined, signal),
    staleTime: 60000,
  })
  if (!minutes && !genre && !movies.data?.length) return null
  return (
    <section className="home-tonight">
      <div>
        <h2>Tonight</h2>
        <select aria-label="Time available" value={minutes} onChange={(e) => limit(e.target.value)}>
          <option value="">Any length</option>
          {[60, 90, 120, 150, 180].map((m) => (
            <option key={m} value={m}>
              Up to {m} min
            </option>
          ))}
        </select>
        <select aria-label="Tonight’s mood" value={genre} onChange={(e) => choose(e.target.value)}>
          <option value="">Any mood</option>
          {Object.entries({
            Comedy: 'Lighthearted',
            Adventure: 'Adventurous',
            Thriller: 'Suspenseful',
            Romance: 'Romantic',
            Family: 'Family night',
            Mystery: 'Intriguing',
            Drama: 'Dramatic',
            Horror: 'Scary',
            Documentary: 'Curious',
          }).map(([key, label]) => (
            <option key={key} value={key}>
              {label}
            </option>
          ))}
        </select>
      </div>
      {movies.data?.length ? (
        <DetailStrip variant="recent" title="Ready to watch">
          {movies.data.map((item) => (
            <Card
              key={item.id}
              item={item}
              request={request}
              note={[
                item.runtime ? item.runtime + ' min' : item.year,
                item.fit ? 'For you' : item.rating ? '★ ' + item.rating.toFixed(1) : 'On disk',
              ]
                .filter(Boolean)
                .join(' · ')}
            />
          ))}
        </DetailStrip>
      ) : movies.isLoading ? (
        <p role="status">Finding a match…</p>
      ) : movies.error ? (
        <p role="alert">
          Couldn’t load movies. <button onClick={() => void movies.refetch()}>Retry</button>
        </p>
      ) : (
        <p>
          No unwatched movies on disk match.{' '}
          <button
            onClick={() => {
              limit('')
              choose('')
            }}
          >
            Reset filters
          </button>
        </p>
      )}
    </section>
  )
}

function Upcoming({ context: { request, enabled } }: { context: Context }) {
  const path = 'calendar?pastDays=0&futureDays=30&unmonitored=true'
  const { data } = useQuery({
    queryKey: ['calendar', path],
    queryFn: ({ signal }) => request<Release[]>(path, undefined, signal),
  })
  const items = data?.filter((i) => enabled.includes(i.section) && !i.hasFile).slice(0, 24)
  if (!items?.length) return null
  return (
    <DetailStrip
      variant="recent"
      title="Coming soon"
      actions={
        <a className="recent-history" href="#/tools/calendar">
          Calendar
          <ChevronRight />
        </a>
      }
    >
      {items.map((item) => (
        <Card
          key={item.uid}
          item={item}
          request={request}
          note={countdown(item.startDate) ?? formatDate(item.startDate)}
        />
      ))}
    </DetailStrip>
  )
}
function useRequests({ user, request }: Context, path: string, enabled = true) {
  return (
    useQuery({
      queryKey: ['recommendations', user.id, 'watchlist', path],
      queryFn: ({ signal }) => request<{ items: Wanted[] }>(path, undefined, signal),
      enabled,
      refetchInterval: 60000,
    }).data?.items ?? []
  )
}

const labels = {
  resume: 'Continue playing',
  picks: 'For you',
  recent: 'Recently imported',
  tonight: 'Tonight',
  upcoming: 'Coming soon',
}
type Row = keyof typeof labels
const rows = Object.keys(labels) as Row[]
function readLayout(key: string) {
  try {
    const stored = JSON.parse(preference(key) || '[]') as Row[]
    if (Array.isArray(stored) && stored.length && stored.every((id) => rows.includes(id)))
      return [...new Set(stored)]
  } catch {
    /* Use the original order when browser storage is unavailable. */
  }
  return rows
}

export function HomeRows({
  context,
  children,
  recent,
}: {
  context: Context
  children: ReactNode
  recent: ReactNode
}) {
  const key = 'hamster.home.' + context.user.id
  const [visible, update] = useState(() => readLayout(key))
  const [customize, edit] = useState(false)
  const ready = useRequests(context, 'me/requests').filter((i) => isNewRequest(context.user.id, i))
  const pending = useRequests(context, 'requests/pending', context.user.isAdmin).filter(
    (i) => i.status === 'pending'
  )
  function save(order: Row[]) {
    update(order)
    preference(key, JSON.stringify(order))
  }
  function move(from: number, to: number) {
    const next = visible.slice()
    next.splice(to, 0, ...next.splice(from, 1))
    save(next)
  }
  const blocks = {
    resume: <ContinuePlaying context={context} />,
    picks: children,
    recent,
    tonight: context.enabled.includes('movies') && <Tonight context={context} />,
    upcoming: <Upcoming context={context} />,
  }
  return (
    <div className="home-rows">
      <div className="home-actions">
        {ready.length > 0 && (
          <a href="#/requests">
            <Bell />
            {ready.length === 1 && ready[0].title
              ? ready[0].title
              : ready.length + ' requests'}{' '}
            ready
          </a>
        )}
        {pending.length > 0 && (
          <a href="#/tools/watchlist/pending">
            {pending.length} awaiting approval
            <ChevronRight />
          </a>
        )}
        <button aria-label="Customize" title="Customize overview" onClick={() => edit(true)}>
          <SlidersHorizontal />
          Customize
        </button>
      </div>
      {visible.map((id) => (
        <div key={id} className="home-row">
          {blocks[id]}
        </div>
      ))}
      {!visible.includes('picks') && (
        <p className="no-home-rows">
          No titles to show yet. <a href="#/tools/discover/movies">Explore movies</a>
        </p>
      )}
      {customize && (
        <Sheet title="Customize overview" close={() => edit(false)}>
          <div className="home-layout">
            <p>
              Choose and arrange rows on this device. Empty rows appear when there’s something to
              show.
            </p>
            {[...visible, ...rows.filter((id) => !visible.includes(id))].map((id, i) => (
              <div key={id}>
                <label>
                  <input
                    type="checkbox"
                    checked={visible.includes(id)}
                    disabled={visible.length === 1 && visible[0] === id}
                    onChange={(e) =>
                      save(e.target.checked ? [...visible, id] : visible.filter((v) => v !== id))
                    }
                  />
                  {labels[id]}
                </label>
                {visible.includes(id) && (
                  <>
                    <button
                      className="icon"
                      aria-label={'Move ' + labels[id] + ' up'}
                      disabled={!i}
                      onClick={() => move(i, i - 1)}
                    >
                      <ArrowUp />
                    </button>
                    <button
                      className="icon"
                      aria-label={'Move ' + labels[id] + ' down'}
                      disabled={i === visible.length - 1}
                      onClick={() => move(i, i + 1)}
                    >
                      <ArrowDown />
                    </button>
                  </>
                )}
              </div>
            ))}
            <footer>
              <button onClick={() => save(rows)}>Restore defaults</button>
              <button className="primary" onClick={() => edit(false)}>
                Done
              </button>
            </footer>
          </div>
        </Sheet>
      )}
    </div>
  )
}
