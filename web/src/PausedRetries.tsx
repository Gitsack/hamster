import { useEffect, useRef, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { TimerOff } from 'lucide-react'
import type { Context } from './Tools'
import { formatDate } from './formatDate'
import { pausedRetriesPath, resumedMessage } from './queue'

type Paused = {
  itemId: string
  section: string
  parentId: string
  title: string
  at: string
  by: string
}

/** Every title with paused retries. The only place left once its failure is archived. */
export default function PausedRetries({ context }: { context: Context }) {
  const { request, user, writable } = context
  const cache = useQueryClient()
  const key = ['retry-pauses', user.id]
  const query = useQuery({
    queryKey: key,
    queryFn: ({ signal }) => request<Paused[]>('automation/pauses', undefined, signal),
    staleTime: 0,
  })
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const [error, setError] = useState('')
  const rows = query.data ?? []
  const section = useRef<HTMLElement>(null)
  const outcome = useRef<HTMLParagraphElement>(null)
  const [linked] = useState(() => location.hash === pausedRetriesPath)
  useEffect(() => {
    if (!linked) return
    section.current?.scrollIntoView({ block: 'start' })
    section.current?.focus({ preventScroll: true })
  }, [linked, query.isSuccess])
  async function resume(row: Paused) {
    setBusy(true)
    setNotice('')
    setError('')
    try {
      await request('automation/pauses/' + row.itemId, undefined, undefined, 'DELETE')
      setNotice(resumedMessage(row.title))
      void cache.invalidateQueries({ queryKey: ['activity', user.id] })
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Check the server connection.')
    } finally {
      await query.refetch()
      setBusy(false)
      // The pressed button is gone, or was disabled in the meantime.
      requestAnimationFrame(() => outcome.current?.focus())
    }
  }
  if (query.isError)
    return (
      <p role="alert">
        Couldn’t load paused retries. {query.error.message}{' '}
        <button onClick={() => void query.refetch()}>Retry</button>
      </p>
    )
  if (!rows.length && !notice) return null
  return (
    <section
      className="automation-paused"
      aria-label="Paused retries"
      ref={section}
      tabIndex={-1}
    >
      <h2>
        <TimerOff /> Paused retries {!!rows.length && <span>{rows.length}</span>}
      </h2>
      {!!rows.length && (
        <p>
          Hamster sends no release of these titles by itself. Their jobs in your download clients stay
          as they are, and you can still choose a release.
        </p>
      )}
      {rows.map((row) => (
        <div className="automation-decision" key={row.itemId}>
          <div>
            <a href={'#/' + row.section + '/' + row.parentId}>{row.title}</a>
            <p>
              Paused by {row.by}, {formatDate(row.at, 'relative')}
            </p>
          </div>
          {writable && (
            <button
              disabled={busy}
              aria-label={'Resume retries · ' + row.title}
              onClick={() => void resume(row)}
            >
              Resume retries
            </button>
          )}
        </div>
      ))}
      {notice && (
        <p role="status" ref={outcome} tabIndex={-1}>
          {notice}
        </p>
      )}
      {error && (
        <p role="alert" ref={outcome} tabIndex={-1}>
          {error}
        </p>
      )}
    </section>
  )
}
