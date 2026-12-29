import { useId, useRef, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ArrowDownToLine, ChevronRight } from 'lucide-react'
import type { Api } from './api'
import type { User } from './types'
import type { Context } from './Tools'
import { CatalogCover } from './CatalogCover'
import { mediaTarget, transferCover, type Entry } from './queue'
import './download-summary.css'

export type Counts = {
  active: number
  failed: number
  stalled?: number
  failedRoutine: number
  archived: number
  importing: number
  stuckImporting: number
  unmatchedPending: number
  unreachable?: { name: string; type: string }[]
}

export function useActivityCounts(request: Api, user: User) {
  return useQuery({
    queryKey: ['activityCounts', user.id],
    queryFn: ({ signal }) => request<Counts>('activity/counts', undefined, signal),
    refetchInterval: 15000,
  })
}

export function DownloadSummary({
  context,
  alerts = true,
}: {
  context: Context
  /** False where the same problems are already listed next to it. */
  alerts?: boolean
}) {
  const { request, user } = context
  const counts = useActivityCounts(context.request, context.user)
  const activity = counts.data
  const queue = useQuery({
    queryKey: ['dashboard-queue', user.id],
    queryFn: ({ signal }) => request<Entry[]>('queue', undefined, signal),
    enabled: !!activity?.active,
    refetchInterval: 10000,
    select: (rows) => rows.slice(0, 3),
  })
  return (
    <section className="download-summary">
      <div>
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
                {queue.data.map((row) => {
                  const media = mediaTarget(row.media)
                  const title = media?.title || row.title || 'Download'
                  return (
                    <a
                      key={row.id}
                      href={'#/tools/activity?download=' + encodeURIComponent(row.id)}
                      className="download-line"
                      title={'View transfer · ' + title}
                      data-status={row.status}
                    >
                      {media ? (
                        <CatalogCover section={media.target.section} src={transferCover(row)} />
                      ) : (
                        <ArrowDownToLine />
                      )}
                      <strong>{title}</strong>
                      <small>
                        {row.status === 'downloading'
                          ? Math.round(row.progress ?? 0) + '%'
                          : row.status}
                      </small>
                      <progress aria-label={title} max={100} value={row.progress ?? 0} />
                    </a>
                  )
                })}
                {activity.active > queue.data.length && (
                  <a href="#/tools/activity">
                    +{activity.active - queue.data.length} more in the queue
                  </a>
                )}
              </>
            ) : (
              <p>{activity.active} active</p>
            ))}
          {queue.isError && (
            <p role="alert">
              Couldn’t refresh transfers.{' '}
              <button onClick={() => void queue.refetch()}>Retry</button>
            </p>
          )}
          {activity.importing > 0 && (
            <a href="#/tools/activity/importing">{activity.importing} importing</a>
          )}
          {alerts && activity.failed > 0 && (
            <a className="attention" href="#/tools/activity/failed?severity=attention">
              {activity.failed} failed download{activity.failed === 1 ? '' : 's'}
            </a>
          )}
          {alerts && !!activity.stalled && (
            <a className="attention" href="#/tools/activity">
              {activity.stalled} stalled download{activity.stalled === 1 ? '' : 's'}
            </a>
          )}
          {alerts && activity.stuckImporting > 0 && (
            <a className="attention" href="#/tools/activity/importing">
              {activity.stuckImporting} stuck importing
            </a>
          )}
        </>
      ) : (
        <p>{counts.error ? 'Activity unavailable' : 'Checking activity…'}</p>
      )}
    </section>
  )
}

export function DownloadIndicator({ context }: { context: Context }) {
  const { data } = useActivityCounts(context.request, context.user)
  const id = useId()
  const ref = useRef<HTMLDivElement>(null)
  const [open, setOpen] = useState(false)
  const count = data ? data.active + data.importing : 0
  const problems = data ? data.failed + (data.stalled ?? 0) + data.stuckImporting : 0
  if (!count && !problems && !open) return null
  const label =
    count + ' active downloads and imports' + (problems ? ', ' + problems + ' need attention' : '')
  return (
    <>
      <button
        className="download-trigger"
        popoverTarget={id}
        title={label}
        aria-label={label}
        data-warning={problems > 0}
      >
        <ArrowDownToLine />
        {count || problems}
      </button>
      <div
        popover="auto"
        className="download-flyout"
        id={id}
        ref={ref}
        onToggle={(e) => setOpen(e.newState === 'open')}
        onClick={(event) => {
          if ((event.target as Element).closest('a')) ref.current?.hidePopover()
        }}
      >
        {open && <DownloadSummary context={context} />}
      </div>
    </>
  )
}
