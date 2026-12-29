import { useId, useRef, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ArrowDownToLine, ChevronRight, CircleAlert } from 'lucide-react'
import type { Api } from './api'
import type { User } from './types'
import type { Context } from './Tools'
import { CatalogCover } from './CatalogCover'
import { downloadProblems, movingImportsPath, tally, type Counts } from './activityCounts'
import { mediaTarget, transferCover, type Entry } from './queue'
import './download-summary.css'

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
  const { transfers, imports, moving } = tally(activity)
  const queue = useQuery({
    queryKey: ['dashboard-queue', user.id],
    queryFn: ({ signal }) => request<Entry[]>('queue', undefined, signal),
    enabled: transfers > 0,
    refetchInterval: 10000,
    // Stalled transfers are listed with the problems.
    select: (rows) => rows.filter((row) => !row.stalled).slice(0, 3),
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
          {!moving && <p>Nothing downloading.</p>}
          {transfers > 0 &&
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
                {transfers > queue.data.length && (
                  <a href="#/tools/activity">
                    +{transfers - queue.data.length} more in the queue
                  </a>
                )}
              </>
            ) : (
              <p>{transfers} active</p>
            ))}
          {queue.isError && (
            <p role="alert">
              Couldn’t refresh transfers.{' '}
              <button onClick={() => void queue.refetch()}>Retry</button>
            </p>
          )}
          {imports > 0 && <a href={movingImportsPath}>{imports} importing</a>}
          {alerts &&
            downloadProblems(activity).map(
              ({ id, count, one, many, href, detail }) =>
                count > 0 && (
                  <a key={id} className="attention" href={href}>
                    {count} {count === 1 ? one : many}
                    {detail && <small>{detail}</small>}
                  </a>
                )
            )}
        </>
      ) : (
        <p>{counts.error ? 'Activity unavailable' : 'Checking activity…'}</p>
      )}
    </section>
  )
}

/**
 * The header's downloads button. What is moving and what needs someone are separate
 * figures, and only the second is red.
 */
export function DownloadIndicator({
  context,
  alerts = true,
}: {
  context: Context
  /** False where the page itself already lists the same problems. */
  alerts?: boolean
}) {
  const { data } = useActivityCounts(context.request, context.user)
  const id = useId()
  const ref = useRef<HTMLDivElement>(null)
  const [open, setOpen] = useState(false)
  const { moving, problems: all } = tally(data)
  const problems = alerts ? all : 0
  if (!moving && !problems && !open) return null
  const label =
    'Downloads: ' +
    moving +
    ' in progress' +
    (problems ? ', ' + problems + (problems === 1 ? ' needs' : ' need') + ' attention' : '')
  return (
    <>
      <button className="download-trigger" popoverTarget={id} title={label} aria-label={label}>
        {(moving > 0 || !problems) && (
          <span>
            <ArrowDownToLine />
            {moving}
          </span>
        )}
        {problems > 0 && (
          <span data-alert>
            <CircleAlert />
            {problems}
          </span>
        )}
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
        {open && <DownloadSummary context={context} alerts={alerts} />}
      </div>
    </>
  )
}
