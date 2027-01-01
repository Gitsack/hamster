import { useId, useLayoutEffect, useRef, useState } from 'react'
import { CircleAlert, RotateCw } from 'lucide-react'
import { loadAdvice } from './apiError'
import './load-failure.css'

type Failure = { error: Error; loading: boolean; retry: () => void }

/**
 * React Query drops the error of a list without data as soon as it tries again. Keep it until
 * the answer is in, so the message and the focused button do not disappear under the reader.
 */
export function useLoadFailure(
  id: string,
  error: Error | null,
  loading: boolean,
  refetch: () => void
): Failure | undefined {
  const [last, setLast] = useState<{ id: string; error: Error }>()
  const current = error ? { id, error } : loading && last?.id === id ? last : undefined
  if (current?.id !== last?.id || current?.error !== last?.error) setLast(current)
  const retried = useRef(false)
  const failed = !!current
  useLayoutEffect(() => {
    if (failed) return
    // The button went with the message. Continue from the heading, not the top of the page.
    if (retried.current && document.activeElement === document.body)
      document.querySelector<HTMLElement>('main h1')?.focus({ preventScroll: true })
    retried.current = false
  }, [failed])
  return (
    current && {
      error: current.error,
      loading,
      retry: () => {
        if (loading) return
        retried.current = true
        refetch()
      },
    }
  )
}

/** A list, or with `title` a whole page, that did not load. `stale` means an earlier answer is still on screen. */
export function LoadFailure({
  noun,
  title = `Couldn’t load ${noun}`,
  stale = false,
  error,
  loading,
  retry,
}: Failure & { stale?: boolean } & ({ noun: string; title?: undefined } | { noun?: undefined; title: string })) {
  const text = useId()
  return (
    <div className="load-failure" data-stale={stale || undefined}>
      <CircleAlert aria-hidden />
      {/* A new element per attempt, so failing the same way twice is announced twice. */}
      <div key={String(loading)} id={text} role={loading ? undefined : 'alert'}>
        <h2>{stale ? `Couldn’t refresh ${noun}` : title}</h2>
        <p>
          {stale && 'You are seeing what loaded earlier. '}
          {loadAdvice(error)}
        </p>
      </div>
      {/* aria-disabled keeps keyboard focus here while it runs. */}
      <button type="button" aria-describedby={text} aria-disabled={loading} onClick={retry}>
        <RotateCw aria-hidden /> {loading ? 'Retrying…' : 'Retry'}
      </button>
    </div>
  )
}
