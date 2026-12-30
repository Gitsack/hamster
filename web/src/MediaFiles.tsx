import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { FileRow } from './FileRow'
import { FileQuality, type QualityOrigin } from './FileQuality'
import { FileRemoval } from './FileRemoval'
import type { Api } from './api'
import type { ItemDetail, Section } from './types'
import './media-files.css'

type Props = {
  admin: boolean
  item: ItemDetail
  request: Api
  writable: boolean
  section: Section
  refresh: () => void
}
type Link = {
  id: string
  episodeId?: string
  label?: string
  path: string
  size?: number | string
  quality?: string | null
  origin?: QualityOrigin | null
}

export default function MediaFiles({ admin, item, request, writable, section, refresh }: Props) {
  const [review, setReview] = useState<Link>()
  const [notice, setNotice] = useState('')
  const base = section + '/' + item.id
  const query = useQuery({
    queryKey: ['media-links', base],
    enabled: admin,
    queryFn: ({ signal }) => request<Link[]>('files/links/' + base, undefined, signal),
    staleTime: 0,
    refetchOnWindowFocus: false,
  })
  const primary = item.movieFile ?? item.file
  const description = item.movieFile?.summary || item.file?.format
  const kind = section === 'tvshows' ? 'episodes' : section === 'albums' ? 'tracks' : section
  return (
    <div className="media-links">
      {notice && <p role="status">{notice}</p>}
      {admin && query.error && <p role="alert">{query.error.message}</p>}
      {(!admin || query.isError) && primary && (
        <FileRow
          label="Primary"
          path={primary.path}
          size={primary.size}
          info={description ?? undefined}
          quality={
            <FileQuality
              quality={item.movieFile?.quality}
              origin={item.movieFile?.qualityOrigin}
            />
          }
          download={item.downloadUrl}
        />
      )}
      {admin && query.isPending && <p>Loading files…</p>}
      {admin && query.data?.length === 0 && <p>No primary files in the library.</p>}
      {admin &&
        !query.isError &&
        query.data?.map((file) => (
          <FileRow
            key={file.id}
            label={
              file.label ||
              (section === 'albums'
                ? 'Track'
                : file.id === primary?.id
                  ? 'Primary'
                  : 'Library file')
            }
            size={file.size ?? (file.id === primary?.id ? primary.size : undefined)}
            path={file.path}
            info={file.id === primary?.id ? (description ?? undefined) : undefined}
            quality={<FileQuality quality={file.quality} origin={file.origin} />}
            download={'/api/v1/files/' + kind + '/' + encodeURIComponent(file.id) + '/download'}
            remove={
              writable
                ? () => {
                    setNotice('')
                    setReview(file)
                  }
                : undefined
            }
          />
        ))}
      {review && admin && writable && (
        <FileRemoval
          request={request}
          title={[item.title, review.label].filter(Boolean).join(' · ')}
          section={section}
          id={item.id}
          episodeId={review.episodeId}
          files={[review]}
          close={() => setReview(undefined)}
          removed={(message) => {
            setReview(undefined)
            setNotice(message)
            refresh()
          }}
        />
      )}
    </div>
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
