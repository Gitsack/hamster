import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ArrowRight, ChevronDown, History } from 'lucide-react'
import type { Api } from './api'
import { EntryRow, dayLabel, eventFilters, historyPath } from './Activity'
import { isSeries } from './kinds'
import { type Entry, type HistoryPick, titleHistoryParam } from './queue'
import type { ItemDetail, Section, User } from './types'
import './title-history.css'

type Page = { data: Entry[]; meta?: { total: number } }
type Props = { request: Api; user: User; item: ItemDetail; section: Section }

const LIMIT = 20
const filters = eventFilters.filter((f) =>
  ['all', 'failures', 'grabbed', 'imported', 'deleted', 'renamed'].includes(f.id)
)
const ignore = async () => {}

function seasonName(season: number) {
  return season === 0 ? 'Specials' : 'Season ' + season
}

/** Grabs, imports and failures for one title, read lazily from Activity history. */
export default function TitleHistory({ request, user, item, section }: Props) {
  const [open, setOpen] = useState(false)
  const [pick, setPick] = useState<HistoryPick>({})
  const [event, setEvent] = useState('all')
  // Members only see their own requests' downloads, never deletions or renames.
  const shown = user.isAdmin
    ? filters
    : filters.filter((f) => !['deleted', 'renamed'].includes(f.id))
  const filter = shown.find((f) => f.id === event) ?? shown[0]
  const param = titleHistoryParam(section, item.id, pick)
  const rows = item.rows ?? []
  const seasons =
    section === 'tvshows'
      ? [...new Set(rows.flatMap((r) => (r.seasonNumber != null ? [r.seasonNumber] : [])))].sort(
          (a, b) => (a || Infinity) - (b || Infinity)
        )
      : []
  const episodes =
    pick.season != null ? rows.filter((r) => r.seasonNumber === pick.season && r.episodeId) : []
  const workSection = section === 'artists' ? 'albums' : 'books'
  const works =
    section === 'artists' || section === 'authors'
      ? rows.filter((r) => r.target?.section === workSection)
      : []
  const allWorks =
    section === 'artists'
      ? 'All albums'
      : item.kind === 'manga'
        ? 'All volumes'
        : isSeries(item.kind)
          ? 'All issues'
          : 'All books'
  const events = useQuery({
    enabled: open,
    queryKey: ['title-history', section, item.id, param, filter.id],
    queryFn: ({ signal }) =>
      request<Page>(
        'history?limit=' +
          LIMIT +
          '&' +
          param +
          (filter.events ? '&eventType=' + filter.events : ''),
        undefined,
        signal
      ),
  })
  const entries = events.data?.data ?? []
  const total = events.data?.meta?.total ?? entries.length
  const days = new Map<string, Entry[]>()
  for (const entry of entries) {
    const day = dayLabel(entry.createdAt)
    days.set(day, [...(days.get(day) ?? []), entry])
  }
  const full = historyPath + '?' + param + (filter.id === 'all' ? '' : '&event=' + filter.id)
  const narrowed = filter.id !== 'all' || pick.season != null || !!pick.episodeId || !!pick.workId
  return (
    <details className="file-section title-history" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>
        <History />
        History
        {events.data && <span>{total === 1 ? '1 event' : total.toLocaleString() + ' events'}</span>}
        <ChevronDown />
      </summary>
      {open && (
        <div className="title-history-body activity-panel">
          <div className="title-history-controls">
            {section === 'tvshows' && seasons.length > 0 && (
              <select
                aria-label="Season"
                value={pick.season ?? ''}
                onChange={(e) =>
                  setPick(e.target.value === '' ? {} : { season: Number(e.target.value) })
                }
              >
                <option value="">All seasons</option>
                {seasons.map((season) => (
                  <option key={season} value={season}>
                    {seasonName(season)}
                  </option>
                ))}
              </select>
            )}
            {episodes.length > 0 && (
              <select
                aria-label="Episode"
                value={pick.episodeId ?? ''}
                onChange={(e) =>
                  setPick({ season: pick.season, episodeId: e.target.value || undefined })
                }
              >
                <option value="">All episodes</option>
                {episodes.map((ep) => (
                  <option key={ep.episodeId} value={ep.episodeId}>
                    {'E' + String(ep.episodeNumber ?? '').padStart(2, '0') + ' · ' + ep.title}
                  </option>
                ))}
              </select>
            )}
            {works.length > 1 && (
              <select
                aria-label={section === 'artists' ? 'Album' : 'Book'}
                value={pick.workId ?? ''}
                onChange={(e) => setPick({ workId: e.target.value || undefined })}
              >
                <option value="">{allWorks}</option>
                {works.map((work) => (
                  <option key={work.target!.id} value={work.target!.id}>
                    {work.title}
                  </option>
                ))}
              </select>
            )}
            <select
              aria-label="Filter events"
              value={filter.id}
              onChange={(e) => setEvent(e.target.value)}
            >
              {shown.map((f) => (
                <option key={f.id} value={f.id}>
                  {f.label}
                </option>
              ))}
            </select>
          </div>
          {events.isPending ? (
            <p role="status" className="title-history-note">
              Loading history…
            </p>
          ) : events.isError ? (
            <p role="alert" className="title-history-note">
              Couldn’t load history. {events.error.message}{' '}
              <button onClick={() => void events.refetch()}>Retry</button>
            </p>
          ) : !entries.length ? (
            <p className="title-history-note">
              {narrowed
                ? 'No matching events.'
                : user.isAdmin
                  ? 'No grabs, imports or failures recorded for this title yet.'
                  : 'Nothing you requested from this title has been downloaded yet.'}
            </p>
          ) : (
            [...days].map(([day, list]) => (
              <section className="activity-group" key={day}>
                <h3>{day}</h3>
                <div className="activity-list">
                  {list.map((row) => (
                    <EntryRow
                      key={row.id}
                      row={row}
                      admin={user.isAdmin}
                      scoped
                      manage={false}
                      busy={false}
                      archived={false}
                      change={ignore}
                      archive={ignore}
                      search={ignore}
                    />
                  ))}
                </div>
              </section>
            ))
          )}
          <div className="title-history-foot">
            {total > entries.length && (
              <small>
                Latest {entries.length} of {total.toLocaleString()}
              </small>
            )}
            <a href={full}>
              Open in Activity <ArrowRight />
            </a>
          </div>
        </div>
      )}
    </details>
  )
}
