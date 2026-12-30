import { useId, useLayoutEffect, useRef } from 'react'
import { createPortal } from 'react-dom'
import { mediaTarget, replaceLabel, retryItem, type Entry } from './queue'
import './media-files.css'
import './stop-download.css'

/** Asks before a stalled download is stopped, because nothing may replace it. */
export function StopDownload({
  row,
  stop,
  close,
}: {
  /** The row as it is now, so the dialog never describes an older state. */
  row: Entry
  stop: () => void
  close: () => void
}) {
  const dialog = useRef<HTMLDialogElement>(null)
  const id = useId()
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])
  return createPortal(
    <dialog
      ref={dialog}
      className="file-removal stop-download"
      aria-labelledby={id}
      aria-describedby={id + 'text'}
      onCancel={(e) => {
        e.preventDefault()
        close()
      }}
      // Browsers close a dialog on a second Escape without asking.
      onClose={() => dialog.current && !dialog.current.open && close()}
    >
      <h2 id={id}>{row.stalled ? 'Stop this download?' : 'No longer stalled'}</h2>
      <strong>{mediaTarget(row.media)?.title || row.title || row.sourceTitle}</strong>
      <div id={id + 'text'}>
        {row.stalled ? (
          <>
            <p>
              This stops the stalled download in {row.downloadClient || 'its download client'} and
              blocks its release. Files already downloaded are kept.
            </p>
            <p>
              {retryItem(row)
                ? 'Hamster then looks for another release once. If it finds none, you will have no replacement.'
                : 'It is not linked to a single title, so Hamster will not look for another release.'}
              {row.retries &&
                (row.retries.paused
                  ? ' Automatic retries stay paused.'
                  : ' Automatic retries stay on.')}
            </p>
          </>
        ) : (
          <p>This download changed in the meantime. Nothing was stopped.</p>
        )}
      </div>
      <footer>
        <button type="button" autoFocus onClick={close}>
          {row.stalled ? 'Cancel' : 'Close'}
        </button>
        {row.stalled && (
          <button
            type="button"
            className="primary"
            onClick={() => {
              // Hands the focus back to the row first, so it can follow the result from there.
              dialog.current!.close()
              stop()
            }}
          >
            {replaceLabel(row)}
          </button>
        )}
      </footer>
    </dialog>,
    document.body
  )
}
