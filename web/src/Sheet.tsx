import { useId, useLayoutEffect, useRef, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { ChevronLeft, ChevronRight, X } from 'lucide-react'

export type Pager = {
  index: number
  total: number
  go: (index: number) => void
}

export function Sheet({
  title,
  children,
  close,
  pager,
  finder,
}: {
  title: string
  children: ReactNode
  close: () => void
  pager?: Pager
  /** The search shortcut may open over this sheet: it is a page of its own, not a form. */
  finder?: boolean
}) {
  const id = useId()
  const dialog = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])
  useLayoutEffect(() => {
    dialog.current!.scrollTop = 0
  }, [pager?.index])

  function step(delta: number) {
    if (!pager) return
    const next = pager.index + delta
    if (next < 0 || next >= pager.total) return
    // Keep keyboard focus in the sheet when the old title's actions unmount.
    const element = dialog.current
    if (element?.querySelector('.sheet-body')?.contains(document.activeElement)) {
      const selector =
        delta < 0 ? '.sheet-pager button:first-child' : '.sheet-pager button:last-child'
      element.querySelector<HTMLButtonElement>(selector)?.focus({ preventScroll: true })
    }
    pager.go(next)
  }

  return createPortal(
    <dialog
      ref={dialog}
      data-finder={finder}
      aria-labelledby={id}
      onCancel={(e) => {
        if (e.target !== e.currentTarget) return
        // The owner decides when the sheet goes, so it can finish work first.
        e.preventDefault()
        close()
      }}
      onClose={(e) => {
        // Browsers close a dialog on a second Escape without asking.
        if (e.target === e.currentTarget && !e.currentTarget.open) close()
      }}
      onKeyDown={(e) => {
        if (!pager || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return
        if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return
        const target = e.target as HTMLElement
        // Portals bubble through React, including nested dialogs. Keep their keys local.
        if (
          target.closest('dialog') !== e.currentTarget ||
          target.closest(
            'input, textarea, select, [contenteditable], [role="tablist"], [role="slider"], .detail-strip, .item-tools, audio, video'
          )
        )
          return
        e.preventDefault()
        step(e.key === 'ArrowLeft' ? -1 : 1)
      }}
      onClick={(e) => {
        if (
          e.target === e.currentTarget &&
          e.clientX < e.currentTarget.getBoundingClientRect().left
        )
          close()
      }}
    >
      <div className="sheet-head line">
        <h2 id={id}>{title}</h2>
        {pager && pager.total > 1 && (
          <div className="sheet-pager" role="group" aria-label="Browse titles">
            <button
              className="icon"
              aria-label="Previous title"
              title="Previous title (←)"
              aria-disabled={pager.index === 0}
              onClick={() => step(-1)}
            >
              <ChevronLeft />
            </button>
            <span aria-live="polite" aria-atomic="true">
              {pager.index + 1} / {pager.total}
            </span>
            <button
              className="icon"
              aria-label="Next title"
              title="Next title (→)"
              aria-disabled={pager.index + 1 === pager.total}
              onClick={() => step(1)}
            >
              <ChevronRight />
            </button>
          </div>
        )}
        <button className="icon" aria-label="Close" onClick={close}>
          <X />
        </button>
      </div>
      <div className="sheet-body">{children}</div>
    </dialog>,
    document.body
  )
}
