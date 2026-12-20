import { useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Files, Unlink, X } from 'lucide-react'
import type { Api } from './api'
import type { ItemDetail, Section } from './types'
import './media-files.css'

type Props = {
  item: ItemDetail
  request: Api
  writable: boolean
  section: Section
  refresh: () => void
}
type Link = { id: string; episodeId?: string; label?: string; path: string }

export default function MediaFiles(props: Props) {
  const [open, setOpen] = useState(false)
  if (!['movies', 'albums', 'books', 'tvshows'].includes(props.section)) return null
  return (
    <>
      <button type="button" aria-haspopup="dialog" onClick={() => setOpen(true)}>
        <Files />
        File links
      </button>
      {open &&
        createPortal(
          <Editor key={props.item.id} {...props} close={() => setOpen(false)} />,
          document.body
        )}
    </>
  )
}

function Editor({
  item,
  request,
  writable,
  section,
  refresh,
  close,
}: Props & { close: () => void }) {
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  const cache = useQueryClient()
  const [review, setReview] = useState<Link[]>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const base = section + '/' + item.id
  const query = useQuery({
    queryKey: ['media-links', base],
    queryFn: ({ signal }) => request<Link[]>('files/links/' + base, undefined, signal),
    staleTime: 0,
    refetchOnWindowFocus: false,
  })
  const groups = new Map<string, Link[]>()
  for (const row of query.data ?? []) {
    const key = row.episodeId ?? item.id
    if (!groups.has(key)) groups.set(key, [])
    groups.get(key)!.push(row)
  }
  async function unlink() {
    if (!review?.length || busy) return
    setBusy(true)
    setError('')
    setNotice('')
    const episode = review[0].episodeId
    try {
      const result = await request<{ unlinked: number }>(
        base + (episode ? '/episodes/' + episode : '') + '/file',
        { mode: 'unlink', fileIds: review.map((row) => row.id) },
        undefined,
        'DELETE'
      )
      setNotice(
        'Removed ' +
          result.unlinked +
          ' file ' +
          (result.unlinked === 1 ? 'link' : 'links') +
          '. Files remain on disk.'
      )
      refresh()
      void cache.invalidateQueries({ queryKey: ['imports', 'targets'] })
      void cache.invalidateQueries({ queryKey: ['episode-editor'] })
      await query.refetch()
    } catch (e) {
      setError((e as Error).message)
      await query.refetch()
    } finally {
      setBusy(false)
      setReview(undefined)
    }
  }
  return (
    <dialog
      className="media-links"
      ref={ref}
      aria-label="Manage file links"
      onCancel={(e) => {
        if (busy) e.preventDefault()
        else close()
      }}
    >
      <header>
        <h2>{item.title}</h2>
        <button className="icon" aria-label="Close file links" onClick={close} disabled={busy}>
          <X />
        </button>
      </header>
      <p>
        Unlinking removes the catalog’s file records and playback access. Files stay on disk and can
        be linked again through Imports.
      </p>
      {notice && <p role="status">{notice}</p>}
      {(error || query.error) && <p role="alert">{error || query.error?.message}</p>}
      {query.isPending ? (
        <p>Loading file links…</p>
      ) : (
        !query.error && !groups.size && <p>No linked files.</p>
      )}
      {(review ? [review] : Array.from(groups.values())).map((rows) => (
        <section key={rows[0].id}>
          <strong>
            {rows[0].label ?? (section === 'albums' ? 'Album files' : 'Linked files')}
          </strong>
          {rows.map((file) => (
            <code key={file.id}>{file.path}</code>
          ))}
          {writable && (
            <footer>
              {review ? (
                <>
                  <button disabled={busy} onClick={() => setReview(undefined)}>
                    Cancel
                  </button>
                  <button className="primary" onClick={() => void unlink()} disabled={busy}>
                    {busy ? 'Unlinking…' : 'Confirm unlink'}
                  </button>
                </>
              ) : (
                <button
                  onClick={() => {
                    setReview(rows)
                    setNotice('')
                    setError('')
                  }}
                >
                  <Unlink />
                  Unlink {rows.length === 1 ? 'file' : 'all ' + rows.length + ' files'}
                </button>
              )}
            </footer>
          )}
        </section>
      ))}
    </dialog>
  )
}

export function SyncAvailability({ request }: { request: Api }) {
  const cache = useQueryClient()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [result, setResult] = useState('')
  async function sync() {
    setBusy(true)
    setError('')
    setResult('')
    try {
      const data = await request<{ results: Record<string, { updated: number }> }>(
        'files/sync-status',
        {}
      )
      setResult(
        'Updated ' +
          Object.entries(data.results)
            .map(([name, value]) => value.updated + ' ' + name)
            .join(' · ')
      )
      void cache.invalidateQueries({ queryKey: ['library'] })
      void cache.invalidateQueries({ queryKey: ['imports', 'targets'] })
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <details className="sync-links">
      <summary>Sync library availability</summary>
      <p>
        Update availability for all libraries from saved file records. This does not inspect or
        change files on disk.
      </p>
      <button type="button" disabled={busy} onClick={() => void sync()}>
        {busy ? 'Syncing…' : 'Sync availability'}
      </button>
      {result && <p role="status">{result}</p>}
      {error && <p role="alert">{error}</p>}
    </details>
  )
}
