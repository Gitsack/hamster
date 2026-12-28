import { useEffect, useState, type RefObject } from 'react'

/** Whether a horizontal row has more content on either side, and a way to page through it. */
export function useOverflow(list: RefObject<HTMLElement | null>, content: unknown) {
  const [back, setBack] = useState(false)
  const [next, setNext] = useState(false)
  useEffect(() => {
    const row = list.current!
    const update = () => {
      setBack(row.scrollLeft > 1)
      setNext(row.scrollLeft + row.clientWidth < row.scrollWidth - 1)
    }
    const observer = new ResizeObserver(update)
    observer.observe(row)
    row.addEventListener('scroll', update)
    update()
    return () => {
      observer.disconnect()
      row.removeEventListener('scroll', update)
    }
  }, [list, content])
  function move(direction: number) {
    const row = list.current!
    row.scrollBy({
      left: direction * row.clientWidth,
      behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth',
    })
  }
  return { back, next, move }
}
