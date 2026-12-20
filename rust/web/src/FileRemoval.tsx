import { useId, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useQueryClient } from '@tanstack/react-query'
import { TriangleAlert, Trash2 } from 'lucide-react'
import { fileSize } from './FileRow'
import type { Api } from './api'
import type { Section } from './types'
import './media-files.css'

type File = { id: string; path: string }
type Preview = { token: string; files: (File & { bytes: number })[] }
type Props = {
  request: Api
  title: string
  section: Section | 'versions'
  id: string
  episodeId?: string
  files: File[]
  close: () => void
  removed: (notice: string) => void
}

export function FileRemoval({
  request,
  title,
  section,
  id,
  episodeId,
  files,
  close,
  removed,
}: Props) {
  const cache = useQueryClient()
  const heading = useId()
  const dialog = useRef<HTMLDialogElement>(null)
  const pending = useRef<AbortController | null>(null)
  const [disk, setDisk] = useState(false)
  const [preview, setPreview] = useState<Preview>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const copy = section === 'versions'
  const subject = copy ? 'copy' : files.length === 1 ? 'file' : files.length + ' files'
  const selection = { section, id, episodeId, files: files.map(({ id, path }) => ({ id, path })) }

  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => {
      pending.current?.abort()
      element.close()
    }
  }, [])

  async function check(enabled: boolean) {
    pending.current?.abort()
    setDisk(enabled)
    setError('')
    setPreview(undefined)
    if (!enabled) return
    const controller = new AbortController()
    pending.current = controller
    try {
      const result = await request<Preview>('files/removal/preview', selection, controller.signal)
      if (controller.signal.aborted) return
      const paths = new Map(result.files.map((file) => [file.id, file.path]))
      if (
        !result.token ||
        result.files.length !== files.length ||
        paths.size !== files.length ||
        files.some((file) => paths.get(file.id) !== file.path)
      ) {
        throw new Error('The files changed. Cancel and review the current files before deleting.')
      }
      setPreview(result)
    } catch (e) {
      if (!controller.signal.aborted) setError((e as Error).message)
    }
  }

  async function confirm() {
    if (busy || (disk && !preview)) return
    setBusy(true)
    setError('')
    try {
      if (disk && preview) {
        await request<{ deleted: number }>('files/removal/confirm', {
          token: preview.token,
          confirm: 'delete',
        })
      } else if (copy) {
        await request(
          'versions/' + id,
          { versionId: id, confirm: 'unlink', path: files[0].path },
          undefined,
          'DELETE'
        )
      } else {
        await request<{ unlinked: number }>('files/removal/detach', selection)
      }
    } catch (e) {
      setError((e as Error).message)
      setPreview(undefined)
      setBusy(false)
      // The server may already have committed before a cleanup or network error.
      refreshFiles(true)
      return
    }
    refreshFiles(copy)
    const noun = copy ? 'Copy' : files.length === 1 ? 'File' : 'Files'
    removed(
      noun + (disk ? ' permanently deleted from disk.' : ' removed from Hamster. Kept on disk.')
    )
  }

  function refreshFiles(includeLibrary: boolean) {
    for (const key of [
      'movie-versions',
      'versionprofiles',
      'version-movies',
      'media-links',
      'episode-editor',
      'imports',
    ]) {
      void cache.invalidateQueries({ queryKey: [key] })
    }
    if (includeLibrary) void cache.invalidateQueries({ queryKey: ['library'] })
  }

  const bytes = preview?.files.reduce((total, file) => total + file.bytes, 0)
  return createPortal(
    <dialog
      className="file-removal"
      ref={dialog}
      aria-labelledby={heading}
      onCancel={(event) => {
        event.preventDefault()
        event.stopPropagation()
        if (!busy) close()
      }}
    >
      <h2 id={heading}>Remove {subject}?</h2>
      <strong>{title}</strong>
      <ul aria-label="Files to remove">
        {files.map((file) => (
          <li key={file.id}>
            <code>{file.path}</code>
          </li>
        ))}
      </ul>
      <p>
        {copy ? 'The primary file stays in your library.' : 'The title stays in your library.'}{' '}
        {!disk &&
          (copy
            ? 'The copy stays on disk and blocks new copies with the same filename.'
            : files.length === 1
              ? 'The file stays on disk and can be added again through Imports.'
              : 'Files stay on disk and can be added again through Imports.')}
      </p>
      <label>
        <input
          type="checkbox"
          checked={disk}
          disabled={busy}
          onChange={(event) => void check(event.target.checked)}
        />
        Also permanently delete from disk
      </label>
      {disk && (
        <div className="file-warning">
          <TriangleAlert />
          <div>
            This will permanently delete {files.length === 1 ? 'the file' : 'all listed files'} from
            disk. This cannot be undone.
            {!preview && !error && <div role="status">Checking files…</div>}
            {bytes !== undefined && <div role="status">{fileSize(bytes)} to delete</div>}
          </div>
        </div>
      )}
      {error && (
        <p role="alert">
          {error}
          {disk && (
            <button type="button" onClick={() => void check(true)}>
              Check again
            </button>
          )}
        </p>
      )}
      <footer>
        <button type="button" disabled={busy} onClick={close}>
          Cancel
        </button>
        <button
          type="button"
          className={disk ? 'destroy' : 'primary'}
          disabled={busy || (disk && !preview)}
          onClick={() => void confirm()}
        >
          {disk && <Trash2 />}
          {disk
            ? busy
              ? 'Deleting…'
              : 'Delete permanently'
            : busy
              ? 'Removing…'
              : 'Remove from Hamster'}
        </button>
      </footer>
    </dialog>,
    document.body
  )
}
