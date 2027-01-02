import { lazy, Suspense, useLayoutEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import { X } from 'lucide-react'
import type { Api } from './api'
import type { Target } from './types'
import { CatalogCover } from './CatalogCover'
import './tools.css'

const Search = lazy(() => import('./Search'))

type Props = {
  request: Api
  writable: boolean
  initialQuery: string
  initialEpisode?: { id: string; code: string }
  target?: Target
  hasFile?: boolean
  image?: string | null
  close: () => void
}

export function ReleaseDialog({ close, image, ...props }: Props) {
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  return createPortal(
    <dialog
      className="workspace release-dialog"
      aria-label="Find releases"
      ref={ref}
      onCancel={(event) => {
        event.stopPropagation()
        if (event.target === event.currentTarget) close()
      }}
    >
      <div className="ws-head">
        {props.target && image && <CatalogCover section={props.target.section} src={image} />}
        <div>
          <strong>Find releases</strong>
          {props.target && <p>{props.initialQuery}</p>}
        </div>
        <button className="icon" aria-label="Close releases" onClick={close}>
          <X />
        </button>
      </div>
      <div className="ws-body">
        <Suspense fallback={<p role="status">Loading…</p>}>
          {/* Another title starts over, so no result or choice carries across. */}
          <Search
            key={[props.target?.section, props.target?.id, props.initialQuery].join('/')}
            {...props}
            autoSearch
          />
        </Suspense>
      </div>
    </dialog>,
    document.body
  )
}
