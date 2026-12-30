import { useContext, useState, type ReactNode } from 'react'
import {
  CheckCircle2,
  CircleDashed,
  CircleDot,
  ChevronDown,
  Clock3,
  CirclePlus,
  CircleMinus,
  Trash2,
  SlidersHorizontal,
  Check,
  Search,
} from 'lucide-react'
import type { ItemDetail, DetailRow } from './types'
import type { Api } from './api'
import type { Context } from './Tools'
import { useWatchedEpisodes, WatchedToggle } from './WatchedControls'
import { seasonMark } from './watched'
import { airsToday } from './releaseDay'
import { seasonsOf } from './seasons'
import { SeasonBrowser } from './SeasonBrowser'
import { RefreshShow } from './TvRemoval'
import { MediaActions } from './Player'
import { ReleaseDialog } from './ReleaseDialog'
import { releaseQuery } from './kinds'
import { NextUp } from './ShowPlayback'
import AddEpisodes from './AddEpisodes'
import {
  GuideActions,
  episodeCode as code,
  episodeLabel,
  episodeState,
  useGuide,
  type Guide,
} from './SeriesGuide'
import './episodes.css'
import './episode-guide.css'
import { artworkBox, artworkUrl } from './artwork'

function codes(rows: DetailRow[]) {
  const rest = rows.length - 3
  return rows.slice(0, 3).map(code).join(', ') + (rest > 0 ? ' and ' + rest + ' more' : '')
}

/** Names the episodes a season mark treats differently, before and after it is used. */
function markNote({ watched, skipped, early }: ReturnType<typeof seasonMark>) {
  const why = 'not on disk and may not have aired yet.'
  return [
    early.length > 0 && 'Mark unwatched also clears ' + codes(early) + '.',
    skipped.length > 0 &&
      (watched
        ? 'Still unwatched: ' + codes(skipped) + ', ' + why
        : 'Mark watched skips ' + codes(skipped) + ': ' + why),
  ]
    .filter(Boolean)
    .join(' ')
}

function Episode({
  item,
  row,
  guide,
  managing,
  watched,
  context,
  find,
}: {
  item: ItemDetail
  row: DetailRow
  watched: boolean
  context?: Context
  guide: Guide
  managing: boolean
  find: (row: DetailRow) => void
}) {
  const [expanded, setExpanded] = useState(false)
  const [failed, setFailed] = useState(false)
  const state = episodeState(row)
  const due = airsToday(row) && 'Airs today'
  const Icon = row.downloading
    ? CircleDot
    : row.available
      ? CheckCircle2
      : row.requested || due || state === 'Upcoming'
        ? Clock3
        : CircleDashed
  const description = (
    <>
      {artworkUrl(row.artwork, 'thumb') && !failed && (
        <img
          alt=""
          src={artworkUrl(row.artwork, 'thumb')}
          width={artworkBox.backdrop.width}
          height={artworkBox.backdrop.height}
          referrerPolicy="no-referrer"
          loading="lazy"
          decoding="async"
          onError={() => setFailed(true)}
          onLoad={(e) => {
            if (e.currentTarget.naturalWidth <= 2) setFailed(true)
          }}
        />
      )}
      <span>
        <strong>{row.title}</strong>
        <small>
          <Icon aria-label={state === due ? undefined : state} data-state={state} />
          {[code(row), row.meta, due, watched && 'Watched'].filter(Boolean).join(' · ')}
        </small>
      </span>
      {row.overview && <ChevronDown />}
    </>
  )
  return (
    <li>
      <div className="entry">
        {row.overview ? (
          <button
            className="episode-label"
            aria-expanded={expanded}
            onClick={() => setExpanded(!expanded)}
          >
            {description}
          </button>
        ) : (
          <div className="episode-label">{description}</div>
        )}
        {guide.request &&
        row.episodeId &&
        (managing ||
          (!row.media &&
            !row.downloadUrl &&
            (state === 'Missing' || state === due || state === 'Requested'))) ? (
          <div className="episode-buttons">
            {!managing && (
              <button
                className="icon"
                title="Find releases"
                aria-label={'Find releases for ' + code(row)}
                aria-haspopup="dialog"
                onClick={() => find(row)}
              >
                <Search />
              </button>
            )}
            <button
              className="guide-request"
              disabled={guide.busy}
              onClick={() =>
                guide.submit('episodes/' + row.episodeId + '/request', {
                  requested: !row.requested,
                })
              }
              aria-label={(row.requested ? 'Unrequest ' : 'Request ') + code(row)}
              title={row.requested ? 'Clear request and keep files' : 'Request this episode'}
              aria-pressed={!!row.requested}
            >
              {row.requested ? <CircleMinus /> : <CirclePlus />}
              <span>{row.requested ? 'Unrequest' : 'Request'}</span>
            </button>
            {managing &&
              !item.tmdbId &&
              !row.requested &&
              !row.available &&
              !row.media &&
              !row.downloadUrl &&
              !row.downloading && (
                <button
                  className="icon episode-remove"
                  title="Remove episode"
                  aria-label={'Remove ' + code(row)}
                  disabled={guide.busy}
                  onClick={() => {
                    if (
                      window.confirm(
                        'Remove “' +
                          row.title +
                          '” (' +
                          code(row) +
                          ') from ' +
                          item.title +
                          ' for everyone? This cannot be undone.'
                      )
                    )
                      void guide.submit('episodes/' + row.episodeId, { confirm: true }, 'DELETE')
                  }}
                >
                  <Trash2 />
                </button>
              )}
          </div>
        ) : row.media || row.downloadUrl ? (
          <MediaActions item={item} row={row} />
        ) : (
          state !== due && <small>{state}</small>
        )}
        {context?.writable && !managing && row.episodeId && (row.available || watched) && (
          <WatchedToggle
            context={context}
            kind="episode"
            ids={[row.episodeId]}
            sources={[row.media?.src]}
            watched={watched}
            name={code(row)}
          />
        )}
      </div>
      {expanded && <p>{row.overview}</p>}
    </li>
  )
}

export default function Episodes({
  item,
  request,
  jobs,
  matching,
  context,
}: {
  item: ItemDetail
  context?: Context
  request?: Api
  jobs?: boolean
  matching?: ReactNode
}) {
  const [manage, setManage] = useState(false)
  const [seasonBusy, setSeasonBusy] = useState(false)
  const refresh = useContext(RefreshShow)
  const [release, setRelease] = useState<DetailRow>()
  const actions = useGuide(request, item.id)
  const busy = actions.busy || seasonBusy
  const guide = { ...actions, busy }
  const [selected, select] = useState<number>()
  const [query, search] = useState('')
  const [onDisk, filter] = useState(false)
  const [limit, setLimit] = useState(40)
  const rows = item.rows ?? []
  const { watched } = useWatchedEpisodes(item.id, context)
  const seen = (row: DetailRow) => !!row.episodeId && !!watched?.has(row.episodeId)
  const seasons = seasonsOf(rows)
  if (!seasons.length && !request) return null
  const managing = !!request && (manage || !seasons.length)
  const focus = seasons.find((s) => s.number === selected) ?? seasons[0]
  const current = focus?.number ?? 1
  const season = focus?.episodes ?? []
  const mark = seasonMark(season, seen)
  const words = query.toLowerCase().trim().split(/\s+/)
  const searching = !!words[0]
  const matches = (searching ? rows : season).filter((row) => {
    if (onDisk && !row.available) return false
    if (!searching) return true
    if (query.toUpperCase() === code(row)) return true
    if (/^s\d+e\d{2,}$/i.test(query)) return false
    const text = [row.title, code(row), row.group, row.meta, row.airDate].join(' ').toLowerCase()
    return words.every((word) => text.includes(word))
  })
  function show(row: DetailRow) {
    select(row.seasonNumber)
    filter(false)
    search(code(row))
    setLimit(40)
  }
  function choose(n: number) {
    filter(false)
    select(n)
    search('')
    setLimit(40)
  }
  return (
    <section className="episode-list" aria-label="Episodes">
      <NextUp item={item} context={context} show={show} />
      <SeasonBrowser
        title={item.title}
        showId={item.id}
        request={request}
        seasons={seasons}
        current={focus}
        choose={choose}
        busy={busy}
        onBusy={setSeasonBusy}
        searching={searching}
        watched={season.filter(seen).length}
        mark={
          context?.writable &&
          watched &&
          focus &&
          mark.rows.length > 0 && (
            <WatchedToggle
              key={current}
              context={context}
              kind="episode"
              ids={mark.rows.map((row) => row.episodeId!)}
              sources={mark.rows.map((row) => row.media?.src)}
              watched={mark.watched}
              name={focus.name}
              text="season"
              note={markNote(mark)}
            />
          )
        }
        header={
          request &&
          rows.length > 0 && (
            <button
              disabled={busy}
              className="manage-episodes"
              title={managing ? 'Done managing episodes' : 'Manage episodes'}
              aria-label={managing ? 'Done managing episodes' : 'Manage episodes'}
              aria-pressed={managing}
              onClick={() => setManage(!manage)}
            >
              {managing ? <Check /> : <SlidersHorizontal />}
              <span>{managing ? 'Done' : 'Manage'}</span>
            </button>
          )
        }
      >
        {!searching && season.length > 1 && season.length <= 100 && (
          <div className="episode-map" role="group" aria-label="Find an episode">
            {season.map((row) => (
              <button
                key={code(row)}
                data-state={episodeState(row)}
                data-watched={seen(row) || undefined}
                title={[row.title, episodeLabel(row), seen(row) && 'Watched', row.meta]
                  .filter(Boolean)
                  .join(' · ')}
                aria-label={
                  code(row) + ' · ' + episodeLabel(row) + (seen(row) ? ' · Watched' : '')
                }
                onClick={() => show(row)}
              >
                {row.episodeNumber}
              </button>
            ))}
          </div>
        )}
        <GuideActions
          key={String(managing)}
          item={item}
          guide={guide}
          season={current}
          jobs={jobs}
          managing={managing}
        >
          {!item.tmdbId && (
            <AddEpisodes guide={guide} rows={rows} current={current} onAdded={choose} />
          )}
          {matching}
        </GuideActions>
        {searching && (
          <div className="episode-results">
            <h2>
              {matches.length} {matches.length === 1 ? 'match' : 'matches'}
            </h2>
            <button onClick={() => choose(current)}>Back to {focus?.name}</button>
          </div>
        )}
        {(rows.length > 1 || searching) && (
          <div className="work-search">
            <input
              type="search"
              aria-label="Search episodes"
              placeholder="Search all seasons"
              value={query}
              onChange={(e) => {
                search(e.target.value)
                setLimit(40)
              }}
            />
            <button
              aria-pressed={onDisk}
              onClick={() => {
                filter(!onDisk)
                setLimit(40)
              }}
            >
              <CheckCircle2 />
              On disk
            </button>
          </div>
        )}
        {rows.length > 0 && !matches.length && <p>No matching episodes.</p>}
        <ul>
          {matches.slice(0, limit).map((row) => (
            <Episode
              find={setRelease}
              guide={guide}
              managing={managing}
              watched={seen(row)}
              context={context}
              item={item}
              row={row}
              key={row.episodeId ?? code(row)}
            />
          ))}
        </ul>
        {matches.length > limit && (
          <button className="more" onClick={() => setLimit(limit + 40)}>
            Show more ({matches.length - limit} remaining)
          </button>
        )}
      </SeasonBrowser>
      {request && release?.episodeId && (
        <ReleaseDialog
          request={request}
          writable
          initialQuery={releaseQuery(item)}
          initialEpisode={{ id: release.episodeId, code: code(release) }}
          image={item.posterUrl}
          target={{ section: 'tvshows', id: item.id }}
          close={() => {
            setRelease(undefined)
            refresh()
          }}
        />
      )}
    </section>
  )
}
