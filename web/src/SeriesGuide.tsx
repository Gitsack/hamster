import { useContext, useState, type ReactNode } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { BellPlus, BellRing, CirclePlus, RefreshCw } from 'lucide-react'
import type { ItemDetail, DetailRow } from './types'
import type { Api } from './api'
import { distance } from './releaseDay'
import { RefreshShow } from './TvRemoval'
import { useLeftover } from './useLeftover'

export function episodeCode(row: {
  seasonNumber?: number | null
  episodeNumber?: number | null
}) {
  return (
    'S' +
    String(row.seasonNumber).padStart(2, '0') +
    'E' +
    String(row.episodeNumber).padStart(2, '0')
  )
}
export function episodeState(row: DetailRow) {
  return row.downloading
    ? 'Downloading'
    : row.available
      ? 'Available'
      : row.requested
        ? 'Requested'
        : distance(row.airDate) > 0
          ? 'Upcoming'
          : 'Missing'
}
export function useGuide(request: Api | undefined, { id, tmdbId, title }: ItemDetail) {
  const leftover = useLeftover(request, 'request')
  const refresh = useContext(RefreshShow)
  const cache = useQueryClient()
  const prefix = 'tvshows/' + id + '/'
  const [busy, working] = useState(false)
  const [notice, setNotice] = useState('')
  const [error, setError] = useState('')
  const futureKey = ['future', id]
  async function submit(
    path: string,
    body: { requested?: boolean; [key: string]: unknown } = {},
    method = 'POST',
    /** What this makes wanted, so files an undo left behind can be used instead. */
    wanted?: { seasons?: number[]; episode?: number }
  ) {
    if (!request || busy) return false
    working(true)
    setError('')
    setNotice('')
    try {
      if (
        wanted &&
        !(await leftover.confirm({ kind: 'tv', id: String(tmdbId ?? id), title, ...wanted }))
      )
        return false
      const reply = await request<{ count?: number; enabled?: boolean }>(
        prefix + path,
        body,
        undefined,
        method
      )
      if (path === 'future') {
        cache.setQueryData(futureKey, reply)
        setNotice(
          reply.enabled
            ? 'Following new episodes.'
            : 'Stopped following. Existing requests stay in place.'
        )
      } else {
        refresh()
        for (const queryKey of [['episode-editor', id], ['missing'], ['recommendations']])
          void cache.invalidateQueries({ queryKey })
        if (method === 'DELETE' || path.endsWith('/episodes')) {
          void cache.invalidateQueries({ queryKey: ['imports', 'targets'] })
          setNotice(method === 'DELETE' ? 'Episode removed.' : 'Episodes added.')
        } else
          setNotice(
            reply.count !== undefined
              ? reply.count + ' requested.'
              : path.endsWith('guide')
                ? 'Episode guide refreshed.'
                : body.requested === false
                  ? 'Episode request cleared. Files are kept.'
                  : 'Episode requested.'
          )
      }
      return true
    } catch (e) {
      setError((e as Error).message)
      return false
    } finally {
      working(false)
    }
  }
  return { prefix, request, submit, busy, notice, error, futureKey, sheet: leftover.sheet }
}
export type Guide = ReturnType<typeof useGuide>

export function GuideActions({
  item,
  guide,
  season,
  jobs,
  managing,
  children,
}: {
  item: ItemDetail
  guide: Guide
  season: number
  jobs?: boolean
  managing: boolean
  children?: ReactNode
}) {
  const [action, select] = useState<'missing' | 'future' | 'guide'>()
  const [number, pick] = useState(season)
  const { prefix, request, submit, busy, notice, error, futureKey } = guide
  const tmdb = /^[1-9]\d{0,8}$/.test(String(item.tmdbId))
  const follow = useQuery({
    queryKey: futureKey,
    queryFn: ({ signal }) =>
      request!<{ enabled: boolean; failed?: boolean }>(prefix + 'future', undefined, signal),
    enabled: managing && !!request && tmdb,
    retry: false,
  })
  if (!request) return null
  const missing = (item.rows ?? []).filter(
    (r) => r.seasonNumber && episodeState(r) === 'Missing'
  ).length
  const following = follow.data?.enabled
  async function apply() {
    const success = await (action === 'missing'
      ? submit('request-missing', {}, 'POST', {})
      : action === 'guide'
        ? submit('season/' + number + '/guide')
        : submit('future', { enabled: !following }, 'PUT'))
    if (success) select(undefined)
  }
  return (
    <div className="guide-actions">
      {managing && (
        <div className="guide-buttons">
          {children}
          {missing > 0 && (
            <button
              disabled={busy}
              aria-expanded={action === 'missing'}
              onClick={() => select(action === 'missing' ? undefined : 'missing')}
            >
              <CirclePlus />
              Request missing ({missing})
            </button>
          )}
          {tmdb && (
            <>
              <button
                disabled={busy || !follow.data}
                aria-pressed={!!following}
                aria-expanded={action === 'future'}
                onClick={() => select(action === 'future' ? undefined : 'future')}
              >
                {following ? <BellRing /> : <BellPlus />}
                {following ? 'Following new episodes' : 'Follow new episodes'}
              </button>
              <button
                disabled={busy}
                aria-expanded={action === 'guide'}
                onClick={() => {
                  pick(season)
                  select(action === 'guide' ? undefined : 'guide')
                }}
              >
                <RefreshCw />
                Refresh guide
              </button>
            </>
          )}
        </div>
      )}
      {managing && action && (
        <div className="guide-confirm">
          {action === 'missing' ? (
            <p>
              Request all missing episodes across regular seasons, including those with no air date.
              Upcoming episodes and specials stay out.
            </p>
          ) : action === 'future' ? (
            <p>
              {following
                ? 'Stop checking TMDB for new episodes? This keeps existing requests.'
                : 'Check the two newest seasons on TMDB twice daily and request regular episodes as they air. This also applies to known episodes in earlier seasons.'}{' '}
              {jobs === false && 'Automatic checks are paused until background jobs are enabled.'}
            </p>
          ) : (
            <>
              <p>
                Update artwork, titles and air dates from TMDB. This adds new episodes and keeps
                your files and requests.
              </p>
              <label>
                Season{' '}
                <input
                  type="number"
                  min={0}
                  max={999}
                  required
                  value={Number.isNaN(number) ? '' : number}
                  onChange={(e) => pick(e.target.valueAsNumber)}
                />{' '}
                <small>0 for specials</small>
              </label>
            </>
          )}
          <div className="guide-buttons">
            <button
              className="primary"
              disabled={
                busy ||
                (action === 'guide' && (!Number.isInteger(number) || number < 0 || number > 999))
              }
              onClick={apply}
            >
              {action === 'missing'
                ? 'Request episodes'
                : action === 'guide'
                  ? 'Update guide'
                  : following
                    ? 'Stop following'
                    : 'Follow episodes'}
            </button>
            <button disabled={busy} onClick={() => select(undefined)}>
              Cancel
            </button>
          </div>
        </div>
      )}
      {managing && follow.isError && tmdb && (
        <p role="alert">
          Couldn’t load following status.{' '}
          <button onClick={() => void follow.refetch()}>Retry</button>
        </p>
      )}
      {follow.data?.failed && (
        <p role="alert">The last guide update failed. Check your TMDB settings.</p>
      )}
      {notice && <p role="status">{notice}</p>}
      {error && <p role="alert">{error}</p>}
    </div>
  )
}
