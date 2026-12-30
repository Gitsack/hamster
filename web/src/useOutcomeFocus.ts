import { useEffect, useRef } from 'react'

/**
 * Leads the keyboard to the outcome of slow work, unless the person has moved on by then.
 *
 * Call `follow` when the work starts and the function it returns when the work is done.
 * Focusing another control, pressing or touching anywhere else, or leaving the view in the
 * meantime counts as moving on. A pressed button that got disabled or removed does not.
 */
export function useOutcomeFocus(view: string) {
  const outcome = useRef<HTMLDivElement>(null)
  const watching = useRef<AbortController>(null)
  // Going back or forward leaves the view without any focus or pointer event.
  useEffect(() => () => watching.current?.abort(), [view])
  function follow() {
    watching.current?.abort()
    const watch = new AbortController()
    watching.current = watch
    const { signal } = watch
    const start = document.activeElement
    const pressed = start === document.body ? null : start
    const moved = (event: Event) => {
      if (!pressed?.contains(event.target as Node)) watch.abort()
    }
    document.addEventListener('focusin', moved, { capture: true, signal })
    document.addEventListener('pointerdown', moved, { capture: true, signal })
    return () =>
      requestAnimationFrame(() => {
        if (!signal.aborted) outcome.current?.focus()
        watch.abort()
      })
  }
  return { outcome, follow }
}
