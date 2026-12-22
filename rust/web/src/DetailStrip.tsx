import { useEffect, useRef, useState, type ReactNode } from 'react'
import { ChevronLeft, ChevronRight } from 'lucide-react'

export function DetailStrip({
  title,
  children,
  variant,
  more,
  actions,
}: {
  title: string
  children: ReactNode
  variant: 'cast' | 'similar' | 'genres' | 'explore' | 'recent'
  more?: string
  actions?: ReactNode
}) {
  const list = useRef<HTMLUListElement>(null)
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
  }, [children])
  function move(direction: number) {
    const row = list.current!
    row.scrollBy({
      left: direction * row.clientWidth,
      behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth',
    })
  }
  return (
    <section className={'detail-strip detail-' + variant} aria-label={title}>
      <div>
        <h2>{title}</h2>
        {actions}
        {more && (
          <a className="explore-all" aria-label={'See all ' + title.toLowerCase()} href={more}>
            See all
          </a>
        )}
        {(back || next) && (
          <>
            <button
              className="icon"
              aria-label={'Previous ' + title.toLowerCase()}
              disabled={!back}
              onClick={() => move(-1)}
            >
              <ChevronLeft />
            </button>
            <button
              className="icon"
              aria-label={'Next ' + title.toLowerCase()}
              disabled={!next}
              onClick={() => move(1)}
            >
              <ChevronRight />
            </button>
          </>
        )}
      </div>
      <ul
        ref={list}
        tabIndex={0}
        aria-label={title === 'Recently imported' ? 'Recent imports' : title}
      >
        {children}
      </ul>
    </section>
  )
}
