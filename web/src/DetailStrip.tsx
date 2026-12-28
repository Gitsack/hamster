import { useRef, type ReactNode } from 'react'
import { ChevronLeft, ChevronRight } from 'lucide-react'
import { useOverflow } from './useOverflow'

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
  const { back, next, move } = useOverflow(list, children)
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
