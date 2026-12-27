import { lazy, Suspense, useLayoutEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import { X } from 'lucide-react'
import type { Api } from './api'
import type { Target } from './types'
import './tools.css'

const Search = lazy(() => import('./Search'))

type Props = {
  request: Api
  writable: boolean
  initialQuery: string
  target?: Target
  close: () => void
}

export function ReleaseDialog({ close, ...props }: Props) {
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
        <strong>Find releases</strong>
        <button className="icon" aria-label="Close releases" onClick={close}>
          <X />
        </button>
      </div>
      <div className="ws-body">
        <Suspense fallback={<p role="status">Loading…</p>}>
          <Search {...props} />
        </Suspense>
      </div>
    </dialog>,
    document.body
  )
}
