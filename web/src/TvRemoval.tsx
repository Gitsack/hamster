import { createContext, useEffect, useId, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useQueryClient } from '@tanstack/react-query'
import { HardDrive, Trash2, TriangleAlert } from 'lucide-react'
import type { Api } from './api'
import { seasonName } from './seasons'
import { fileSize } from './FileRow'
import './tv-removal.css'

// Refresh the open details sheet after editing its content.
export const RefreshShow = createContext<(requestedSeasons?: number[]) => void>(() => {})

type Props = { request: Api; showId: string }
type Preview = {
  token: string
  title: string
  seasonNumber: number | null
  episodeCount: number
  files: { id: string; path: string; bytes: number }[]
  deleteFiles: boolean
}

function count(n: number, noun: string) {
  return n.toLocaleString() + ' ' + noun + (n === 1 ? '' : 's')
}

export function TvRemoval({
  request,
  showId,
  seasonNumber,
  close,
  removed,
}: Props & {
  seasonNumber?: number
  close: () => void
  removed: (deleted: number) => void
}) {
  const cache = useQueryClient()
  const dialog = useRef<HTMLDialogElement>(null)
  const heading = useId()
  const [disk, setDisk] = useState(false)
  const [preview, setPreview] = useState<Preview>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [attempt, retry] = useState(0)
  const path = 'tvshows/' + showId + '/removal/'
  const whole = seasonNumber === undefined
  const action = whole ? 'Remove from library' : 'Unrequest season'
  function invalidate() {
    // Keep the list and checkbox in place while the fresh review is in flight.
    setPreview((current) => current && { ...current, token: '' })
  }

  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])

  useEffect(() => {
    const controller = new AbortController()
    setError('')
    const body = whole ? { deleteFiles: disk } : { seasonNumber, deleteFiles: disk }
    request<Preview>(path + 'preview', body, controller.signal)
      .then((result) => {
        if (controller.signal.aborted) return
        if (
          !result.token ||
          result.seasonNumber !== (seasonNumber ?? null) ||
          result.deleteFiles !== disk ||
          !Array.isArray(result.files) ||
          result.files.some((f) => (disk && !f.path) || !Number.isFinite(f.bytes))
        ) {
          throw new Error('The review did not match your selection. Check again before continuing.')
        }
        setPreview(result)
      })
      .catch((e) => {
        if (!controller.signal.aborted) setError((e as Error).message)
      })
    return () => controller.abort()
  }, [request, path, whole, seasonNumber, disk, attempt])

  const files = preview?.files ?? []
  const ready = !!preview?.token && preview.deleteFiles === disk && (!disk || files.length > 0)
  async function confirm() {
    if (!ready || !preview || busy) return
    setBusy(true)
    setError('')
    try {
      const result = await request<{ deleted: number }>(path + 'confirm', {
        token: preview.token,
        confirm: disk ? 'delete' : 'keep',
      })
      removed(result.deleted)
    } catch (e) {
      setError((e as Error).message)
      invalidate()
      setBusy(false)
    } finally {
      // A connection error can follow a committed change. Never reuse that token.
      for (const key of [
        ['episode-editor', showId],
        ['media-links', 'tvshows/' + showId],
        ['movie-versions', showId],
        ['version-movies'],
        ['imports'],
        ['calendar'],
        ['dashboard'],
        ['recommendations'],
        ['explore'],
        ['activity'],
      ]) {
        void cache.invalidateQueries({ queryKey: key })
      }
    }
  }

  return createPortal(
    <dialog
      className="file-removal tv-removal"
      ref={dialog}
      aria-labelledby={heading}
      onCancel={(e) => {
        e.preventDefault()
        e.stopPropagation()
        if (!busy) close()
      }}
    >
      <h2 id={heading}>{action}?</h2>
      {preview && (
        <>
          <strong>
            {preview.title}
            {!whole && ' · ' + seasonName(seasonNumber)}
          </strong>
          <p>
            {whole
              ? 'This removes the show and its episodes from the shared library for everyone.'
              : 'This clears requests for every episode in this season. The show and episode list stay in the shared library.'}
          </p>
          <div className="tv-removal-summary">
            <HardDrive />
            {count(preview.episodeCount, 'episode')} · {count(files.length, 'file')} ·{' '}
            {fileSize(files.reduce((sum, f) => sum + f.bytes, 0))}
          </div>
          {!!files.length && (
            <ul aria-label="Files to review" tabIndex={0}>
              {files.map((file) => (
                <li key={file.id}>
                  <code>{file.path || 'Unknown path'}</code>
                  <span>{fileSize(file.bytes)}</span>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
      {!preview?.token && !error && <p role="status">Checking episodes and files…</p>}
      {(disk || !!files.length) && (
        <label>
          <input
            type="checkbox"
            checked={disk}
            disabled={busy}
            onChange={(event) => {
              invalidate()
              setError('')
              setDisk(event.target.checked)
            }}
          />
          Also permanently delete from disk
        </label>
      )}
      {disk ? (
        <div className="file-warning">
          <TriangleAlert />
          <span>
            {preview && !files.length
              ? 'No files to delete. Uncheck this option to continue.'
              : 'All listed files will be permanently deleted from disk. This cannot be undone.'}
          </span>
        </div>
      ) : (
        <p className="tv-retain">Files stay on disk.</p>
      )}
      {error && (
        <p role="alert">
          {error}
          <button type="button" onClick={() => retry((n) => n + 1)}>
            Check again
          </button>
        </p>
      )}
      <footer>
        <button type="button" disabled={busy} onClick={close}>
          Cancel
        </button>
        <button
          type="button"
          className={disk ? 'destroy' : 'primary'}
          disabled={!ready || busy}
          onClick={confirm}
        >
          {disk && <Trash2 />}
          {busy ? 'Applying…' : disk ? 'Delete permanently' : action}
        </button>
      </footer>
    </dialog>,
    document.body
  )
}
