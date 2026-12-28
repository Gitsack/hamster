import { useEffect, useState, type RefObject } from 'react'
import { Maximize, Minimize } from 'lucide-react'
import { pickerOpen } from './playerKeys'

// iPhone Safari can only show the video itself full screen, with its own controls.
type PhoneVideo = HTMLVideoElement & { webkitEnterFullscreen?: () => void }
const supported = () =>
  document.fullscreenEnabled || 'webkitEnterFullscreen' in HTMLVideoElement.prototype

/**
 * Full screen covers the whole player, not just the video. The browser's own controls
 * show the wrong time and cannot seek while the server converts the file.
 */
export function useFullscreen(container: RefObject<HTMLElement | null>, enabled: boolean) {
  const [active, setActive] = useState(false)
  const [idle, setIdle] = useState(false)
  useEffect(() => {
    const update = () =>
      setActive(!!container.current && document.fullscreenElement === container.current)
    document.addEventListener('fullscreenchange', update)
    return () => document.removeEventListener('fullscreenchange', update)
  }, [container])
  // The queue moved on to music, or the video was minimized.
  useEffect(() => {
    if (active && !enabled) void document.exitFullscreen().catch(() => {})
  }, [active, enabled])
  // Hide the controls while a full-screen video plays untouched.
  useEffect(() => {
    const node = container.current
    if (!active || !node) return
    let timer = 0
    function wake(event?: Event) {
      // A tap wakes on click, so it cannot press a control that was still hidden.
      if (event instanceof PointerEvent && event.type === 'pointermove') {
        if (event.pointerType === 'touch') return
      }
      setIdle(false)
      clearTimeout(timer)
      timer = window.setTimeout(() => {
        const busy = node!.querySelector('video')?.paused !== false
        const menu = Array.from(node!.querySelectorAll('select')).some(pickerOpen)
        if (busy || menu) wake()
        else setIdle(true)
      }, 3000)
    }
    const events = ['pointermove', 'click', 'keydown', 'pause']
    for (const name of events) node.addEventListener(name, wake, true)
    wake()
    return () => {
      clearTimeout(timer)
      setIdle(false)
      for (const name of events) node.removeEventListener(name, wake, true)
    }
  }, [active, container])
  function toggle() {
    const node = container.current
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
    else if (node?.requestFullscreen) void node.requestFullscreen().catch(() => {})
    else {
      try {
        node?.querySelector<PhoneVideo>('video')?.webkitEnterFullscreen?.()
      } catch {
        /* The video has not loaded yet. */
      }
    }
  }
  return { active, idle, toggle }
}

export function PlayerFullscreen({ active, toggle }: { active: boolean; toggle: () => void }) {
  if (!supported()) return null
  const label = active ? 'Exit full screen' : 'Full screen'
  return (
    <button className="icon" aria-label={label} title={label + ' (f)'} onClick={toggle}>
      {active ? <Minimize /> : <Maximize />}
    </button>
  )
}
