import { useQuery } from '@tanstack/react-query'
import { CalendarClock, CheckCircle2, Play, RotateCcw, RotateCw } from 'lucide-react'
import type { Context } from './Tools'
import type { DetailRow, ItemDetail } from './types'
import { clock } from './clock'
import { minutes, type NextEpisode, type RowEntry } from './continuePlaying'
import { MediaActions, useEntryPlayer, type Position } from './Player'
import { countdown } from './releaseDay'
import { useIdentity } from './identity'
import { episodeCode } from './SeriesGuide'
import { showStart } from './showStart'
import { upcoming } from './watched'
import { useWatchedEpisodes } from './WatchedControls'

const episodePath = '/api/v1/playback/episode/'

/** An episode of the list in the shape of a dashboard entry. */
function rowEntry(item: ItemDetail, row: DetailRow): RowEntry {
  return {
    id: row.media!.src.slice(episodePath.length),
    kind: 'episode',
    itemId: item.id,
    section: 'tvshows',
    title: row.title,
    subtitle: item.title + ' · S' + row.seasonNumber + ' E' + row.episodeNumber,
    art: item.posterUrl ?? undefined,
    at: '',
    start: 0,
    transcode: false,
    show: item.title,
    seasonNumber: row.seasonNumber,
    episodeNumber: row.episodeNumber,
    duration: row.media!.duration,
    next: true,
  }
}

/** What this account plays next in a show. Uses the dashboard's data and rules. */
function useShowStart(item: ItemDetail, context?: Context) {
  const player = useEntryPlayer()
  const user = context?.user.id
  const synced = !!context?.writable
  const positions = useQuery({
    queryKey: ['resume', user],
    enabled: synced,
    refetchInterval: 30000,
    queryFn: ({ signal }) => context!.request<Position[]>('user/resume', undefined, signal),
  })
  const next = useQuery({
    queryKey: ['resume', user, 'next', item.id],
    enabled: !!context,
    refetchInterval: 60000,
    queryFn: ({ signal }) =>
      context!.request<NextEpisode[]>('user/next?show=' + item.id, undefined, signal),
  })
  const { watched, isLoading } = useWatchedEpisodes(item.id, context)
  const rows = item.rows ?? []
  // A read-only server keeps no positions, so this device's own count there.
  const local = () =>
    rows
      .flatMap((row) => {
        const mark = row.media && player.saved(row.media.src)
        if (!mark) return []
        const { start, transcode, updated } = mark
        const at = new Date(updated).toISOString()
        return [{ ...rowEntry(item, row), next: false, start, transcode, at }]
      })
      .sort((a, b) => Date.parse(b.at) - Date.parse(a.at))
  const places = synced ? positions.data : local()
  const loading = !context?.ready || positions.isLoading || next.isLoading || isLoading
  const known = !loading && places && next.data && watched
  const start = known ? showStart(item.id, rows, watched, places, next.data) : undefined
  const entry = start && ('entry' in start ? start.entry : rowEntry(item, start.row))
  const at = (entry && player.place(entry)?.start) || 0
  const identity = useIdentity(context, !!start)
  return {
    loading,
    failed: !loading && !known,
    identity,
    start,
    entry,
    at,
    code: entry && episodeCode(entry),
    play: () => entry && player.start(entry),
  }
}

export function ShowActions({ item, context }: { item: ItemDetail; context?: Context }) {
  const { loading, failed, identity, start, entry, at, code, play } = useShowStart(item, context)
  if (!item.rows?.some((row) => row.media)) return null
  // Without the viewer's place, any single episode would be a guess.
  if (failed || (start && identity.failed)) return <MediaActions item={item} />
  if (loading)
    return (
      <div className="media-buttons show-play">
        <button className="primary" disabled aria-busy="true">
          <Play />
          Play
        </button>
      </div>
    )
  if (!start || !entry) return null
  const again = start.state === 'done' && start.again
  const verb = start.state === 'resume' ? 'Resume' : again ? 'Replay' : 'Play'
  const place = start.state === 'resume' ? ' at ' + clock(at) : ''
  return (
    <div className="media-buttons show-play">
      <button
        className="primary"
        {...identity.veil}
        aria-label={verb + ' ' + code + ' ' + entry.title + place}
        title={verb + ' ' + code + ' · ' + entry.title + place}
        onClick={play}
      >
        {again ? <RotateCcw /> : <Play />}
        <span>
          {verb} {code}
          {place && <span className="resume-time"> · {clock(at)}</span>}
        </span>
      </button>
    </div>
  )
}

/** The line above the seasons: what plays next, or where the show stands. */
export function NextUp({
  item,
  context,
  show,
}: {
  item: ItemDetail
  context?: Context
  /** Find an episode in the list. */
  show: (row: DetailRow) => void
}) {
  const { loading, identity, start, entry, at, code, play } = useShowStart(item, context)
  if (loading) return null
  const ahead = upcoming(item.rows ?? [])
  const airing = ahead && (
    <button className="episode-upcoming" onClick={() => show(ahead)}>
      <CalendarClock />
      <strong>{countdown(ahead.airDate)}</strong>
      <span>
        {episodeCode(ahead)} · {ahead.title}
      </span>
    </button>
  )
  // Before a viewer has started, the next air date matters more.
  if (!start || (start.state === 'new' && ahead)) return airing ?? null
  if (identity.failed)
    return (
      <>
        <button
          key="next"
          className="episode-upcoming"
          aria-disabled={identity.checking}
          onClick={() => !identity.checking && void identity.check()}
        >
          <RotateCw />
          <strong>Couldn’t load what’s next</strong>
          <span>{identity.checking ? 'Trying again…' : 'Retry'}</span>
        </button>
        {start.state === 'done' && airing}
      </>
    )
  if (start.state === 'done')
    return (
      <>
        <p className="episode-upcoming episode-done" {...identity.veil}>
          <CheckCircle2 />
          <strong>
            {start.all
              ? start.more
                ? 'All episodes on disk watched'
                : 'All episodes watched'
              : 'Nothing new after ' + episodeCode(start.last!)}
          </strong>
        </p>
        {airing}
      </>
    )
  if (!entry) return airing ?? null
  const left =
    start.state === 'resume' && entry.duration && entry.duration > at
      ? minutes(entry.duration - at) + ' left'
      : ''
  return (
    <>
      <button key="next" className="episode-upcoming" {...identity.veil} onClick={play}>
        <Play />
        <strong>
          {start.state === 'resume'
            ? 'Continue'
            : start.state === 'next'
              ? 'Next up'
              : 'Start with'}
        </strong>
        <span>
          {code} · {entry.title}
        </span>
        {left && <small>{left}</small>}
      </button>
    </>
  )
}
