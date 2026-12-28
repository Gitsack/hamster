import { useLayoutEffect, type RefObject } from 'react'

/** Publishes the bar's height so pages can end above it, whatever it currently shows. */
export function usePlayerHeight(bar: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    const element = bar.current!
    const { style } = document.documentElement
    const observer = new ResizeObserver(() => {
      // Expanded video covers the page and leaves its layout alone.
      if (!element.classList.contains('expanded'))
        style.setProperty('--player-height', Math.ceil(element.getBoundingClientRect().height) + 'px')
    })
    observer.observe(element)
    return () => {
      observer.disconnect()
      style.removeProperty('--player-height')
    }
  }, [bar])
}
