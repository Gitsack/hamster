import { useRef, type TouchEvent } from 'react'
import { swipeTurn, type Turn } from './reader'

/** Turns pages by swiping. Pinching, panning a zoomed page and selecting text do not count. */
export function useSwipe(active: boolean, rtl: boolean, turn: (by: Turn) => void) {
  const start = useRef<{ x: number; y: number; at: number }>(undefined)
  return {
    onTouchStart(event: TouchEvent) {
      const zoomed = (window.visualViewport?.scale ?? 1) > 1.01
      const touch = event.touches[0]
      start.current =
        active && !zoomed && event.touches.length === 1
          ? { x: touch.clientX, y: touch.clientY, at: event.timeStamp }
          : undefined
    },
    onTouchEnd(event: TouchEvent) {
      const from = start.current
      start.current = undefined
      if (!from || getSelection()?.type === 'Range') return
      const { clientX, clientY } = event.changedTouches[0]
      const by = swipeTurn(clientX - from.x, clientY - from.y, event.timeStamp - from.at, rtl)
      if (by) turn(by)
    },
    onTouchCancel() {
      start.current = undefined
    },
  }
}
