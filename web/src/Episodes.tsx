import { useContext, useEffect, useRef, useState, type ReactNode } from 'react'
import {
  CheckCircle2,
  CircleDashed,
  CircleDot,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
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
import { RefreshShow, SeasonActions } from './TvRemoval'
import { MediaActions } from './Player'
import { ReleaseDialog } from './ReleaseDialog'
import { releaseQuery } from './kinds'
import AddEpisodes from './AddEpisodes'
import {
  GuideActions,
  NextEpisode,
  episodeCode as code,
  episodeState,
  useGuide,
  type Guide,
} from './SeriesGuide'
import './episodes.css'
import './episode-guide.css'

function name(n: number) {
  return n === 0 ? 'Specials' : 'Season ' + n
}
function Episode({
  item,
  row,
  guide,
  managing,
  find,
}: {
  item: ItemDetail
  row: DetailRow
  guide: Guide
  managing: boolean
  find: (row: DetailRow) => void
}) {
  const [expanded, setExpanded] = useState(false)
  const [failed, setFailed] = useState(false)
  const state = episodeState(row)
  const Icon = row.downloading
    ? CircleDot
    : row.available
      ? CheckCircle2
      : row.requested || state === 'Upcoming'
        ? Clock3
        : CircleDashed
  const description = (
    <>
      {row.artwork && !failed && (
        <img
          alt=""
          src={row.artwork.replace('/original/', '/w300/')}
          referrerPolicy="no-referrer"
          loading="lazy"
          onError={() => setFailed(true)}
          onLoad={(e) => {
            if (e.currentTarget.naturalWidth <= 2) setFailed(true)
          }}
        />
      )}
      <span>
        <strong>{row.title}</strong>
        <small>
          <Icon aria-label={state} data-state={state} />
          {[code(row), row.meta].filter(Boolean).join(' · ')}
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
          (!row.media && !row.downloadUrl && (state === 'Missing' || state === 'Requested'))) ? (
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
          <small>{state}</small>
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
}: {
  item: ItemDetail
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
  const active = useRef<HTMLButtonElement>(null)
  useEffect(() => {
    const button = active.current
    if (!button) return
    const strip = button.parentElement!
    if (
      button.offsetLeft < strip.scrollLeft ||
      button.offsetLeft + button.offsetWidth > strip.scrollLeft + strip.clientWidth
    )
      strip.scrollLeft = button.offsetLeft - 12
  }, [selected])
  const [query, search] = useState('')
  const [onDisk, filter] = useState(false)
  const [limit, setLimit] = useState(40)
  const rows = item.rows ?? []
  const seasons = new Map<number, DetailRow[]>()
  for (const row of rows) {
    const n = row.seasonNumber!
    if (!seasons.has(n)) seasons.set(n, [])
    seasons.get(n)!.push(row)
  }
  if (!seasons.size && !request) return null
  const managing = !!request && (manage || !seasons.size)
  const numbers = [...seasons.keys()].sort((a, b) => (a || Infinity) - (b || Infinity))
  const current = selected !== undefined && seasons.has(selected) ? selected : (numbers[0] ?? 1)
  const index = numbers.indexOf(current)
  const season = seasons.get(current) ?? []
  const words = query.toLowerCase().trim().split(/\s+/)
  const searching = !!words[0]
  const matches = (searching ? rows : season).filter((row) => {
    if (onDisk && !row.available) return false
    if (!searching) return true
    if (query.toUpperCase() === code(row)) return true
    if (/^s\d+e\d{2,}$/i.test(query)) return false
    const text = [row.title, code(row), row.group, row.meta].join(' ').toLowerCase()
    return words.every((word) => text.includes(word))
  })
  function show(row: DetailRow) {
    select(row.seasonNumber)
    filter(false)
    search(code(row))
    setLimit(40)
  }
  function choose(n: number) {
    select(n)
    search('')
    setLimit(40)
  }
  return (
    <section className="episode-list" aria-label="Episodes">
      <div className="season-header">
        <div>
          <h2>Episodes</h2>
          {!!rows.length && (
            <small>
              {searching
                ? matches.length + (matches.length === 1 ? ' match' : ' matches')
                : season.filter((row) => row.available).length +
                  ' of ' +
                  season.length +
                  ' on disk'}
            </small>
          )}
        </div>
        {request && rows.length > 0 && (
          <button
            disabled={busy}
            className="manage-episodes"
            aria-label={managing ? 'Done managing episodes' : 'Manage episodes'}
            aria-pressed={managing}
            onClick={() => setManage(!manage)}
          >
            {managing ? <Check /> : <SlidersHorizontal />}
            {managing ? 'Done' : 'Manage'}
          </button>
        )}
      </div>
      <NextEpisode rows={rows} show={show} />
      {numbers.length &&
      (numbers.length <= 5 || numbers.some((n) => !!seasons.get(n)?.[0].seasonPoster)) ? (
        <div className="season-tabs" role="group" aria-label="Season">
          {numbers.map((n) => {
            const list = seasons.get(n)!
            return (
              <button
                key={n}
                aria-label={name(n)}
                aria-pressed={!searching && current === n}
                onClick={() => choose(n)}
                ref={current === n ? active : undefined}
              >
                {!!list[0].seasonPoster && (
                  <img
                    src={list[0].seasonPoster}
                    loading="lazy"
                    referrerPolicy="no-referrer"
                    alt=""
                    onError={(e) => (e.currentTarget.hidden = true)}
                  />
                )}
                <span>
                  {name(n)}
                  <small>
                    {list.filter((row) => row.available).length} / {list.length}
                  </small>
                </span>
                <progress value={list.filter((row) => row.available).length} max={list.length} />
              </button>
            )
          })}
        </div>
      ) : null}
      {numbers.length > 5 && (
        <div className="season-picker">
          <button
            className="icon"
            aria-label="Previous season"
            onClick={() => choose(numbers[index - 1])}
            disabled={!index}
          >
            <ChevronLeft />
          </button>
          <select
            aria-label="Season"
            value={current}
            onChange={(e) => choose(Number(e.target.value))}
          >
            {numbers.map((n) => {
              const list = seasons.get(n)!
              return (
                <option key={n} value={n}>
                  {name(n)} · {list.filter((row) => row.available).length} / {list.length} on disk
                </option>
              )
            })}
          </select>
          <button
            className="icon"
            aria-label="Next season"
            onClick={() => choose(numbers[index + 1])}
            disabled={index === numbers.length - 1}
          >
            <ChevronRight />
          </button>
        </div>
      )}
      {!searching && season.length > 1 && season.length <= 100 && (
        <div className="episode-map" role="group" aria-label="Find an episode">
          {season.map((row) => (
            <button
              key={code(row)}
              data-state={episodeState(row)}
              title={[row.title, episodeState(row), row.meta].filter(Boolean).join(' · ')}
              aria-label={code(row) + ' · ' + episodeState(row)}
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
          <AddEpisodes
            guide={guide}
            rows={rows}
            current={current}
            onAdded={(n) => {
              filter(false)
              choose(n)
            }}
          />
        )}
        {matching}
      </GuideActions>
      {request && !searching && (
        <SeasonActions
          key={current}
          request={request}
          showId={item.id}
          number={current}
          episodes={season}
          disabled={actions.busy}
          onBusy={setSeasonBusy}
        />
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
