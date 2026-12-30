import { useCallback, useEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'

/**
 * Whether anyone looks at this tab, and whether it is `open` who that is since they came back.
 * Someone else may be the next to see it, so the page has to be covered before that: on leaving,
 * while there is nothing to see. A hidden page is not drawn again until it is shown.
 */
export function useLook() {
  // Numbered, because an answer only counts for the look that it was asked in.
  const [look, setLook] = useState(() => ({
    away: document.hidden,
    open: document.hidden,
    turn: 0,
  }))
  const now = useRef(look)
  useEffect(() => {
    function changed(event: Event) {
      const { away: before, open, turn } = now.current
      const away = event.type === 'pagehide' || document.hidden
      // A return also counts without a leaving before it, but only once.
      const again = event.type === 'visibilitychange' && !away && !open
      if (away === before && !again) return
      now.current = { away, open: true, turn: turn + 1 }
      flushSync(() => setLook(now.current))
    }
    document.addEventListener('visibilitychange', changed)
    addEventListener('pagehide', changed)
    addEventListener('pageshow', changed)
    return () => {
      document.removeEventListener('visibilitychange', changed)
      removeEventListener('pagehide', changed)
      removeEventListener('pageshow', changed)
    }
  }, [])
  /** Which look a question belongs to. */
  const asking = useCallback(() => now.current.turn, [])
  /** The server has said who is signed in, asked in look number `turn`. */
  const settle = useCallback((turn: number) => {
    if (now.current.away || turn !== now.current.turn) return false
    now.current = { ...now.current, open: false }
    setLook(now.current)
    return true
  }, [])
  return { look, asking, settle }
}
