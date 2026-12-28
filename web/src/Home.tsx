import { HomeRows, Preview } from './HomeRows'
import { StreamingBadges } from './StreamingBadges'
import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { BookOpen, ChevronRight, Disc3, Film, Tv } from 'lucide-react'
import Recommendations from './Recommendations'
import type { Context } from './Tools'
import { DownloadSummary } from './DownloadSummary'
import { DetailStrip } from './DetailStrip'
import { SetupChecklist, useSetup } from './SetupChecklist'
import './home.css'
import { artworkBox, artworkUrl } from './artwork'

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
  const box = ['albums', 'artists', 'authors'].includes(item.section)
    ? artworkBox.square
    : artworkBox.poster
  return (
    <a href={'#/' + item.section + '/' + item.id} className={item.section} title={item.title}>
      <span className={'home-art ' + item.section}>
        {artworkUrl(item.art, 'thumb') && !failed ? (
          <img
            src={artworkUrl(item.art, 'thumb')}
            alt=""
            width={box.width}
            height={box.height}
            loading="lazy"
            decoding="async"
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

function Services({ context, summary }: { context: Context; summary?: Dashboard }) {
  const { request, user } = context
  // The setup checklist already lists these with a link to fix them.
  const setup = useSetup(request, user)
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
          {folder.name} is unreachable · imports paused
        </a>
      ))}
      {summary && (
        <>
          {user.isAdmin && !summary.clients && !setup.missing('clients') && (
            <a href="#/tools/download-clients" className="attention">
              No download client enabled
            </a>
          )}
          {user.isAdmin && !summary.indexers && !setup.missing('indexers') && (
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
        {user.isAdmin && <SetupChecklist request={request} user={user} />}
        <HomeRows
          context={context}
          recent={
            recent.length > 0 && (
              <DetailStrip
                variant="recent"
                title="Recently imported"
                actions={
                  <a className="recent-history" href="#/tools/activity/history">
                    History <ChevronRight />
                  </a>
                }
              >
                {recent.map((item) => (
                  <li key={item.section + item.id}>
                    <Recent item={item} request={request} />
                    <Preview request={request} item={item} />
                  </li>
                ))}
              </DetailStrip>
            )
          }
        >
          <Recommendations compact request={request} writable={writable} user={user} />
        </HomeRows>
        <aside className="home-status" aria-label="Library status">
          <DownloadSummary context={context} stuck={summary?.stuck ?? []} />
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
    </section>
  )
}
