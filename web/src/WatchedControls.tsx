import { useId, useMemo, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Eye, EyeOff } from 'lucide-react'
import type { Context } from './Tools'
import type { Section } from './types'
import { usePlaybackHistory, type Position } from './Player'
import { watchStates, type WatchedLibrary, type WatchState } from './watched'
import './watched.css'

/** Watched state for every tile in a section. Undefined until it is known. */
export function useWatchStates(section: Section, context?: Context) {
  const video = section === 'movies' || section === 'tvshows'
  const { data } = useQuery({
    queryKey: ['watched', context?.user.id, 'library'],
    enabled: video && !!context,
    queryFn: ({ signal }) => context!.request<WatchedLibrary>('user/watched', undefined, signal),
  })
  const { data: positions } = useQuery({
    queryKey: ['resume', context?.user.id],
    enabled: section === 'movies' && !!context?.writable,
    queryFn: ({ signal }) => context!.request<Position[]>('user/resume', undefined, signal),
  })
  return useMemo(
    () => (video && data ? watchStates(section, data, positions) : undefined),
    [video, section, data, positions]
  )
}

/** When each episode of a show was watched, by episode. */
export function useWatchedEpisodes(showId: string, context?: Context) {
  const { data, isLoading } = useQuery({
    queryKey: ['watched', context?.user.id, 'show', showId],
    enabled: !!context,
    queryFn: ({ signal }) =>
      context!.request<{ id: string; watchedAt: string }[]>(
        'user/watched/' + showId,
        undefined,
        signal
      ),
  })
  const watched = useMemo(() => data && new Map(data.map((e) => [e.id, e.watchedAt])), [data])
  return { watched, isLoading }
}

export function WatchedMark({ state }: { state?: WatchState }) {
  if (!state) return null
  return (
    <>
      {state.watched && (
        <span className="watched-mark" title="Watched">
          <Eye />
          <span>Watched</span>
        </span>
      )}
      {!!state.progress && state.progress < 1 && (
        <progress
          className="watched-progress"
          aria-label={state.label}
          title={state.label}
          max={1}
          value={state.progress}
        />
      )}
    </>
  )
}

export function WatchedToggle({
  context,
  kind,
  ids,
  sources,
  watched,
  name,
  text,
  note,
}: {
  context: Context
  kind: 'movie' | 'episode'
  ids: string[]
  /** Playback paths whose saved position ends with this change. */
  sources: (string | undefined)[]
  watched: boolean
  name: string
  /** Show a label, such as "season". */
  text?: string
  /** Shown next to the button, for anything its label does not say. */
  note?: string
}) {
  const noteId = useId()
  const cache = useQueryClient()
  const forget = usePlaybackHistory()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const action = watched ? 'unwatched' : 'watched'
  async function change() {
    setBusy(true)
    setError('')
    const userId = context.user.id
    try {
      await context.request(
        'user/watched',
        { userId, kind, ids, watched: !watched },
        undefined,
        'PUT'
      )
      forget(sources)
      await Promise.all(
        ['watched', 'resume'].map((key) => cache.invalidateQueries({ queryKey: [key, userId] }))
      )
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <>
      <button
        className={text ? 'watched-toggle' : 'icon watched-toggle'}
        aria-label={'Mark ' + name + ' ' + action}
        title={error || 'Mark ' + (text ? text + ' ' : '') + action}
        aria-describedby={note ? noteId : undefined}
        data-watched={watched || undefined}
        disabled={busy}
        onClick={change}
      >
        {/* With no label, a lit eye means watched, as it does on tiles. */}
        {watched && text ? <EyeOff /> : <Eye />}
        {text && 'Mark ' + text + ' ' + action}
      </button>
      {note && (
        <small className="watched-note" id={noteId}>
          {note}
        </small>
      )}
      {error && (
        <span role="alert" className="watched-error">
          {error}
        </span>
      )}
    </>
  )
}
