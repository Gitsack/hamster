import { StreamingBadges } from './StreamingBadges'
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { BookOpen, ChevronRight, Disc3, Film, Tv } from 'lucide-react'
import Recommendations from './Recommendations'
import type { Context } from './Tools'
import './home.css'

const shelves = {
  movies: { icon: Film, noun: 'movie', detail: '' },
  tvshows: { icon: Tv, noun: 'episode', detail: 'show' },
  albums: { icon: Disc3, noun: 'album', detail: 'artist' },
  books: { icon: BookOpen, noun: 'book', detail: 'author' },
}
type Shelf = keyof typeof shelves
type Addition = {
  tmdbId?: string
  section: Shelf
  id: string
  title: string
  art: string | null
  imported: string
}
type Dashboard = {
  shelves: Record<Shelf, { owned: number; wanted: number; creators: number }>
  recent: Addition[]
  clients: number
  indexers: number
  prowlarr: boolean
  stuck: string[]
}

function count(n: number, noun: string) {
  return n.toLocaleString() + ' ' + noun + (n === 1 ? '' : 's')
}

function age(date: string) {
  const minutes = Math.floor((Date.now() - Date.parse(date)) / 60000)
  if (minutes < 1) return 'just now'
  if (minutes < 60) return minutes + 'm ago'
  if (minutes < 1440) return Math.floor(minutes / 60) + 'h ago'
  if (minutes < 10080) return Math.floor(minutes / 1440) + 'd ago'
  return new Date(date).toLocaleDateString()
}

function Recent({ item, request }: { item: Addition; request: Context['request'] }) {
  const [failed, setFailed] = useState(false)
  const Icon = shelves[item.section].icon
  return (
    <a href={'#/' + item.section + '/' + item.id} className={item.section} title={item.title}>
      <span className={'home-art ' + item.section}>
        {item.art && !failed ? (
          <img
            src={item.art}
            alt=""
            loading="lazy"
            referrerPolicy="no-referrer"
            onLoad={(e) => {
              if (e.currentTarget.naturalWidth <= 2) setFailed(true)
            }}
            onError={() => setFailed(true)}
          />
        ) : (
          <Icon />
        )}
      </span>
      {item.tmdbId && (
        <StreamingBadges
          request={request}
          kind={item.section === 'movies' ? 'movie' : 'tv'}
          title={item.title}
          id={String(item.tmdbId)}
        />
      )}
      <strong>{item.title}</strong>
      <time dateTime={item.imported}>{age(item.imported)}</time>
    </a>
  )
}

function Downloads({ context, stuck }: { context: Context; stuck: string[] }) {
  const { request, user } = context
  const counts = useQuery({
    queryKey: ['activityCounts', user.id],
    queryFn: ({ signal }) =>
      request<{ active: number; importing: number; failed: number; stuckImporting: number }>(
        'activity/counts',
        undefined,
        signal
      ),
    refetchInterval: 15000,
  })
  const activity = counts.data
  const queue = useQuery({
    queryKey: ['dashboard-queue', user.id],
    queryFn: ({ signal }) =>
      request<{ id: string; title: string; progress: number; status: string }[]>(
        'queue',
        undefined,
        signal
      ),
    enabled: !!activity?.active,
    refetchInterval: 10000,
    select: (rows) => rows.slice(0, 3),
  })
  return (
    <section>
      <div className="home-heading">
        <h2>Downloads</h2>
        <a href="#/tools/activity">
          Queue <ChevronRight />
        </a>
      </div>
      {activity ? (
        <>
          {!activity.active && !activity.importing && <p>Nothing downloading.</p>}
          {activity.active > 0 &&
            (queue.data?.length ? (
              <>
                {queue.data.map((row) => (
                  <div key={row.id} className="home-download">
                    <div>
                      <span title={row.title}>{row.title}</span>
                      {row.status === 'downloading' ? Math.round(row.progress) + '%' : row.status}
                    </div>
                    <progress aria-label={row.title} max={100} value={row.progress} />
                  </div>
                ))}
                {activity.active > queue.data.length && (
                  <small>+{activity.active - queue.data.length} more in the queue</small>
                )}
              </>
            ) : (
              <p>{activity.active} active</p>
            ))}
          {activity.importing > 0 && <p>{activity.importing} importing</p>}
          {activity.failed > 0 && (
            <a className="attention" href="#/tools/activity/failed">
              {count(activity.failed, 'failed download')}
            </a>
          )}
          {activity.stuckImporting > 0 && (
            <a className="attention" href="#/tools/activity/importing">
              {activity.stuckImporting} stuck importing
            </a>
          )}
          {activity.stuckImporting > 0 && stuck.map((name, i) => <small key={i}>{name}</small>)}
        </>
      ) : (
        <p>{counts.error ? 'Activity unavailable' : 'Checking activity…'}</p>
      )}
    </section>
  )
}

function Services({ context, summary }: { context: Context; summary?: Dashboard }) {
  const { request, user } = context
  const health = useQuery({
    queryKey: ['system', 'health-summary'],
    queryFn: ({ signal }) =>
      request<{ level: string; rootFolders: { name: string; status: string }[] }>(
        'system/health-summary',
        undefined,
        signal
      ),
    enabled: user.isAdmin,
    refetchInterval: 60000,
  })
  const problems = health.data?.rootFolders.filter((folder) => folder.status !== 'ok') ?? []
  const warning = health.error || problems.length || !summary?.clients || !summary.indexers
  return (
    <section aria-label="Services">
      {health.error && (
        <a href="#/tools/system" className="attention">
          Health check unavailable
        </a>
      )}
      {problems.map((folder, i) => (
        <a key={i} href="#/tools/system" className="attention">
          {folder.name} is unreachable
        </a>
      ))}
      {summary && (
        <>
          {user.isAdmin && !summary.clients && (
            <a href="#/tools/download-clients" className="attention">
              No download client enabled
            </a>
          )}
          {user.isAdmin && !summary.indexers && (
            <a href="#/tools/indexers" className="attention">
              No indexer enabled
            </a>
          )}
          <p
            className="home-services"
            data-state={warning ? 'warning' : health.isLoading ? 'pending' : 'ready'}
          >
            {count(summary.clients, 'client')} · {count(summary.indexers, 'indexer')}
            {summary.prowlarr ? ' · Prowlarr' : ''}
          </p>
        </>
      )}
    </section>
  )
}

export default function Home({ context }: { context: Context }) {
  const { request, user, enabled, writable } = context
  const dashboard = useQuery({
    queryKey: ['dashboard', user.id],
    queryFn: ({ signal }) => request<Dashboard>('dashboard', undefined, signal),
    refetchInterval: 60000,
  })
  const summary = dashboard.data
  const visible = (Object.keys(shelves) as Shelf[]).filter(
    (key) =>
      enabled.includes(key) &&
      summary &&
      (summary.shelves[key].owned || summary.shelves[key].wanted)
  )
  const recent =
    summary?.recent.filter((item) => enabled.includes(item.section) && item.title) ?? []
  return (
    <section className="home" aria-label="Library overview">
      <div className="home-dashboard">
        <Recommendations compact request={request} writable={writable} user={user} />
        <aside className="home-status" aria-label="Library status">
          <Downloads context={context} stuck={summary?.stuck ?? []} />
          <section>
            <div className="home-heading">
              <h2>Library</h2>
              <a href={'#/' + (visible[0] ?? enabled[0] ?? 'movies')}>
                Open <ChevronRight />
              </a>
            </div>
            {dashboard.error && (
              <p role="alert">
                Couldn’t load library counts.{' '}
                <button onClick={() => void dashboard.refetch()}>Retry</button>
              </p>
            )}
            {dashboard.isPending && <p>Checking library…</p>}
            {summary && !visible.length && <p>Nothing in the library yet.</p>}
            {summary &&
              visible.map((key) => {
                const { owned, wanted, creators } = summary.shelves[key]
                const { noun, detail, icon: Icon } = shelves[key]
                return (
                  <div key={key} className="home-shelf">
                    <Icon />
                    <div>
                      <a href={'#/' + key}>
                        {count(owned, noun)}
                        {!!creators && detail && <span> · {count(creators, detail)}</span>}
                      </a>
                      {wanted > 0 && (
                        <div>
                          <progress
                            aria-label={noun + 's on disk'}
                            value={owned}
                            max={owned + wanted}
                          />
                          <a href="#/tools/missing">{wanted.toLocaleString()} wanted</a>
                        </div>
                      )}
                    </div>
                  </div>
                )
              })}
          </section>
          {summary && <Services context={context} summary={summary} />}
        </aside>
      </div>
      {recent.length > 0 && (
        <section aria-label="Recently imported">
          <div className="home-heading">
            <h2>Recently imported</h2>
            <a href="#/tools/activity/history">
              History <ChevronRight />
            </a>
          </div>
          <div className="home-recent">
            {recent.map((item) => (
              <Recent key={item.section + item.id} item={item} request={request} />
            ))}
          </div>
        </section>
      )}
    </section>
  )
}
