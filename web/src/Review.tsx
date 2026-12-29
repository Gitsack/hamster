import { useState } from 'react'
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query'
import {
  EyeOff,
  Undo2,
  RefreshCw,
  Trash2,
  LockOpen,
  Link2,
  ChevronLeft,
  ChevronRight,
} from 'lucide-react'
import type { Api } from './api'
import { enumLabel } from './labels'
import { formatDate } from './formatDate'
import { ImportEmpty, ImportRow, mediaKind, fileSize } from './ImportRows'
import { ImportForm } from './Imports'
import './imports.css'

type Row = {
  id: string
  relativePath?: string
  rootFolderId?: string
  fileName?: string
  parsedInfo?: { title?: string; year?: number }
  title?: string
  indexer?: string
  type?: string
  mediaType?: string
  size?: string
  expiresAt?: string
}
const tabs = ['Pending', 'Ignored', 'Matched', 'Blocked releases'] as const
const empty = [
  'No files waiting for review.',
  'No ignored files.',
  'No matched records.',
  'No blocked releases.',
]
type Action = 'pending' | 'ignored' | 'delete' | 'unblock'
type Change = { action: Action; ids: string[] }
const result = {
  pending: 'Moved to pending',
  ignored: 'Ignored',
  delete: 'Deleted scan record',
  unblock: 'Removed block',
}

export default function Review({ request, writable }: { request: Api; writable: boolean }) {
  const [tab, select] = useState<(typeof tabs)[number]>('Pending')
  const [offset, setOffset] = useState(0)
  const [filter, setFilter] = useState('')
  const [media, setMedia] = useState('')
  const [link, setLink] = useState('')
  const [linked, setLinked] = useState('')
  const blocked = tab === 'Blocked releases'
  const cache = useQueryClient()
  const path = blocked ? 'blacklist?' : 'unmatched?status=' + tab.toLowerCase() + '&'
  const rows = useQuery({
    queryKey: ['review', path, offset],
    queryFn: ({ signal }) => request<Row[]>(path + 'offset=' + offset, undefined, signal),
  })
  const stats = useQuery({
    queryKey: ['review', 'stats'],
    queryFn: ({ signal }) => request<Record<string, number>>('unmatched/stats', undefined, signal),
  })
  function refresh() {
    void cache.invalidateQueries({ queryKey: ['activityCounts'] })
    return cache.invalidateQueries({ queryKey: ['review'] })
  }
  const change = useMutation({
    mutationFn: async ({ action, ids }: Change) => {
      if (action === 'unblock' || action === 'delete') {
        await request(
          (action === 'unblock' ? 'blacklist/' : 'unmatched/') + ids[0],
          undefined,
          undefined,
          'DELETE'
        )
        return result[action] + '.'
      }
      const { updated } =
        ids.length === 1
          ? await request<{ updated: number }>(
              'unmatched/' + ids[0],
              { status: action },
              undefined,
              'PUT'
            )
          : await request<{ updated: number }>('unmatched/bulk-update', { status: action, ids })
      return result[action] + ' · ' + updated
    },
    onMutate: () => setLinked(''),
    onSuccess: async (_, { ids }) => {
      if (ids.includes(link)) setLink('')
      if (offset > 0 && rows.data?.length === ids.length) setOffset(offset - 100)
      await refresh()
    },
  })
  const records = rows.data ?? []
  const shown = records.filter(
    (row) =>
      (!media || row.mediaType === media) &&
      [row.fileName, row.relativePath, row.title, row.parsedInfo?.title, row.indexer].some(
        (text) =>
          typeof text === 'string' && text.toLowerCase().includes(filter.trim().toLowerCase())
      )
  )
  const pending = tab === 'Pending'
  const busy = change.isPending
  const total = stats.data?.[tab.toLowerCase()]
  return (
    <section className="import-board">
      <div className="import-heading">
        <h2>
          {blocked ? 'Blocked releases' : tab === 'Matched' ? 'Matched files' : 'Unmatched files'}
        </h2>
        <button
          type="button"
          className="icon"
          aria-label="Refresh review"
          title="Refresh review"
          disabled={busy || rows.isFetching}
          onClick={() => void refresh()}
        >
          <RefreshCw />
        </button>
      </div>
      <div className="import-tabs" role="group" aria-label="Review status">
        {tabs.map((name) => (
          <button
            key={name}
            disabled={busy}
            aria-pressed={tab === name}
            onClick={() => {
              select(name)
              setOffset(0)
              setFilter('')
              setMedia('')
              setLink('')
              setLinked('')
              change.reset()
            }}
          >
            {name}
            {stats.data?.[name.toLowerCase()] != null && (
              <span>{stats.data[name.toLowerCase()]}</span>
            )}
          </button>
        ))}
      </div>
      <p>
        {blocked
          ? 'Active blocks prevent downloads with the same title until they expire.'
          : 'Review files from library scans. Ignoring or deleting a record keeps the file on disk.'}
      </p>
      {(records.length > 0 || offset > 0) && (
        <div className="import-toolbar">
          <input
            type="search"
            aria-label="Search this page"
            placeholder="Search this page…"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
          />
          {!blocked && (
            <select
              aria-label="Media on this page"
              value={media}
              onChange={(e) => setMedia(e.target.value)}
            >
              <option value="">All types</option>
              {[...new Set([...records.map((row) => row.mediaType), media])].map(
                (kind) =>
                  kind && (
                    <option key={kind} value={kind}>
                      {mediaKind(kind)?.[2] ?? kind}
                    </option>
                  )
              )}
            </select>
          )}
          {pending && writable && shown.length > 1 && (
            <button
              disabled={busy}
              onClick={() => {
                if (
                  window.confirm(
                    'Ignore the ' +
                      shown.length +
                      ' visible records on this page? You can reopen them under Ignored.'
                  )
                )
                  change.mutate({ ids: shown.map((row) => row.id), action: 'ignored' })
              }}
            >
              <EyeOff />
              Ignore visible ({shown.length})
            </button>
          )}
        </div>
      )}
      {(rows.error || change.error || stats.error) && (
        <p role="alert">
          {(rows.error || change.error || stats.error)?.message}
        </p>
      )}
      {(linked || change.isSuccess) && <p role="status">{linked || change.data}</p>}
      {rows.isLoading && <p role="status">Loading…</p>}
      {rows.data && !shown.length && (
        <ImportEmpty>
          {records.length
            ? 'No records match these filters on this page.'
            : offset
              ? 'No more records.'
              : empty[tabs.indexOf(tab)]}
        </ImportEmpty>
      )}
      {!!shown.length && (
        <div className="import-list">
          {shown.map((row) => {
            const name = row.fileName || row.title || row.relativePath
            const update = (action: Action) => change.mutate({ action, ids: [row.id] })
            const expiry = row.expiresAt && new Date(row.expiresAt)
            return (
              <ImportRow
                key={row.id}
                kind={row.mediaType}
                title={name}
                path={row.relativePath}
                meta={
                  blocked ? (
                    <>
                      <span>{row.indexer}</span>
                      {row.type && <span>{enumLabel(row.type)}</span>}
                      {expiry && (
                        <span>
                          {expiry.getTime() > Date.now() ? 'Expires ' : 'Expired '}
                          {formatDate(row.expiresAt, 'long')}
                        </span>
                      )}
                    </>
                  ) : (
                    <>
                      <span>
                        {mediaKind(row.mediaType)?.[2] || row.mediaType || 'Unknown type'}
                      </span>
                      {row.size && <span>{fileSize(row.size)}</span>}
                      {typeof row.parsedInfo?.title === 'string' && (
                        <span>
                          {row.parsedInfo.title} {Number(row.parsedInfo.year) || ''}
                        </span>
                      )}
                    </>
                  )
                }
                actions={
                  writable &&
                  (blocked ? (
                    <button
                      disabled={busy}
                      onClick={() => {
                        if (window.confirm('Allow downloads of “' + name + '” again?'))
                          update('unblock')
                      }}
                    >
                      <LockOpen />
                      Unblock
                    </button>
                  ) : (
                    <>
                      {pending && row.relativePath && row.rootFolderId && (
                        <button
                          disabled={busy}
                          aria-expanded={link === row.id}
                          onClick={() => setLink(link === row.id ? '' : row.id)}
                        >
                          <Link2 />
                          Match
                        </button>
                      )}
                      <button
                        disabled={busy}
                        onClick={() => update(pending ? 'ignored' : 'pending')}
                      >
                        {pending ? (
                          <>
                            <EyeOff />
                            Ignore
                          </>
                        ) : (
                          <>
                            <Undo2 />
                            Reopen
                          </>
                        )}
                      </button>
                      <button
                        className="icon"
                        aria-label={'Delete record for ' + name}
                        title="Delete record"
                        disabled={busy}
                        onClick={() => {
                          if (
                            window.confirm(
                              'Delete the scan record for “' +
                                name +
                                '”? The file stays on disk and may appear in the next scan.'
                            )
                          )
                            update('delete')
                        }}
                      >
                        <Trash2 />
                      </button>
                    </>
                  ))
                }
              >
                {writable && link === row.id && row.relativePath && row.rootFolderId && (
                  <ImportForm
                    request={request}
                    initial={{
                      relativePath: row.relativePath,
                      kind: mediaKind(row.mediaType)?.[0] ?? 'movie',
                      rootId: row.rootFolderId,
                    }}
                    onLinked={(message) => {
                      // Linking also moved this record to Matched.
                      change.reset()
                      setLink('')
                      setLinked(message)
                      if (offset > 0 && records.length === 1) setOffset(offset - 100)
                      void refresh()
                    }}
                  />
                )}
              </ImportRow>
            )
          })}
        </div>
      )}
      {(offset > 0 || records.length === 100) && (
        <div className="import-pages">
          <button
            disabled={!offset || busy}
            onClick={() => {
              setOffset(offset - 100)
              setLink('')
            }}
          >
            <ChevronLeft />
            Previous
          </button>
          <span>Page {offset / 100 + 1}</span>
          <button
            disabled={busy || (total != null ? offset + 100 >= total : records.length !== 100)}
            onClick={() => {
              setOffset(offset + 100)
              setLink('')
            }}
          >
            Next
            <ChevronRight />
          </button>
        </div>
      )}
    </section>
  )
}
