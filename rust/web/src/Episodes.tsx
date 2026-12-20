import { useState } from 'react'
import {
  CheckCircle2,
  CircleDashed,
  CircleDot,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Clock3,
} from 'lucide-react'
import type { ItemDetail, DetailRow } from './types'
import type { Api } from './api'
import { SeasonActions } from './TvRemoval'
import { MediaActions } from './Player'
import './episodes.css'

function name(n: number) {
  return n === 0 ? 'Specials' : 'Season ' + n
}
function code(row: DetailRow) {
  return (
    'S' +
    String(row.seasonNumber).padStart(2, '0') +
    'E' +
    String(row.episodeNumber).padStart(2, '0')
  )
}
function Episode({ item, row }: { item: ItemDetail; row: DetailRow }) {
  const [expanded, setExpanded] = useState(false)
  const [failed, setFailed] = useState(false)
  const state = row.downloading
    ? 'Downloading'
    : row.available
      ? 'Available'
      : row.requested
        ? 'Requested'
        : 'Missing'
  const Icon = row.downloading
    ? CircleDot
    : row.available
      ? CheckCircle2
      : row.requested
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
        {row.media || row.downloadUrl ? (
          <MediaActions item={item} row={row} />
        ) : (
          <small>{state}</small>
        )}
      </div>
      {expanded && <p>{row.overview}</p>}
    </li>
  )
}

export default function Episodes({ item, request }: { item: ItemDetail; request?: Api }) {
  const [selected, select] = useState<number>()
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
  if (!seasons.size) return null
  const numbers = [...seasons.keys()].sort((a, b) => (a || Infinity) - (b || Infinity))
  const current = selected !== undefined && seasons.has(selected) ? selected : numbers[0]
  const index = numbers.indexOf(current)
  const season = seasons.get(current)!
  const words = query.toLowerCase().trim().split(/\s+/)
  const searching = !!words[0]
  const matches = (searching ? rows : season).filter((row) => {
    if (onDisk && !row.available) return false
    if (!searching) return true
    const text = [row.title, code(row), row.group, row.meta].join(' ').toLowerCase()
    return words.every((word) => text.includes(word))
  })
  function choose(n: number) {
    select(n)
    search('')
    setLimit(40)
  }
  return (
    <section className="episode-list" aria-label="Episodes">
      <div className="season-header">
        <h2>Episodes</h2>
        <small>
          {searching
            ? matches.length + (matches.length === 1 ? ' match' : ' matches')
            : season.filter((row) => row.available).length + ' of ' + season.length + ' on disk'}
        </small>
      </div>
      {numbers.length <= 5 ? (
        <div className="season-tabs" role="group" aria-label="Season">
          {numbers.map((n) => {
            const list = seasons.get(n)!
            return (
              <button
                key={n}
                aria-label={name(n)}
                aria-pressed={!searching && current === n}
                onClick={() => choose(n)}
              >
                {numbers.length > 3 && n !== 0 ? 'S' + n : name(n)}
                <progress value={list.filter((row) => row.available).length} max={list.length} />
              </button>
            )
          })}
        </div>
      ) : (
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
      {request && !searching && (
        <SeasonActions
          key={current}
          request={request}
          showId={item.id}
          number={current}
          episodes={season}
        />
      )}
      {(rows.length > 8 || seasons.size > 1) && (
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
      {!matches.length && <p>No matching episodes.</p>}
      <ul>
        {matches.slice(0, limit).map((row) => (
          <Episode item={item} row={row} key={code(row)} />
        ))}
      </ul>
      {matches.length > limit && (
        <button className="more" onClick={() => setLimit(limit + 40)}>
          Show more ({matches.length - limit} remaining)
        </button>
      )}
    </section>
  )
}
