import { useId, useLayoutEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import { X } from 'lucide-react'
import './reports.css'

/** Asks for an optional reason before a request is declined. */
export function DeclineRequest({
  title,
  people,
  busy,
  error,
  close,
  decline,
}: {
  title: string
  /** How many people asked for it. */
  people: number
  busy: boolean
  error: string
  close: () => void
  decline: (reason: string) => void
}) {
  const dialog = useRef<HTMLDialogElement>(null)
  const heading = useId()
  const note = useId()
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])
  return createPortal(
    <dialog
      ref={dialog}
      className="report-dialog"
      aria-labelledby={heading}
      onCancel={(event) => {
        event.preventDefault()
        if (!busy) close()
      }}
    >
      <header>
        <div>
          <h2 id={heading}>Decline this request?</h2>
          <p>{title}</p>
        </div>
        <button type="button" className="icon" aria-label="Cancel" disabled={busy} onClick={close}>
          <X />
        </button>
      </header>
      <form
        onSubmit={(event) => {
          event.preventDefault()
          if (!busy) decline(String(new FormData(event.currentTarget).get('reason')).trim())
        }}
      >
        <label>
          Reason (optional)
          <textarea name="reason" rows={3} maxLength={500} autoFocus aria-describedby={note} />
        </label>
        <p id={note} className="report-waiting">
          {people > 1 ? 'The ' + people + ' people who asked see' : 'The person who asked sees'} this
          in Hamster. It is never part of a push notification.
        </p>
        {error && <p role="alert">{error}</p>}
        <button className="primary" disabled={busy}>
          {busy ? 'Declining…' : 'Decline request'}
        </button>
      </form>
    </dialog>,
    document.body
  )
}
