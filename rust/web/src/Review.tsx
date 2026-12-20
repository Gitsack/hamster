import { useState } from 'react'
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query'
import type { Api } from './api'
import './activity.css'
type Row = {
  id: string
  relativePath?: string
  title?: string
  indexer?: string
  mediaType?: string
  expiresAt?: string
}
export default function Review({ request, writable }: { request: Api; writable: boolean }) {
  const [tab, select] = useState('Pending')
  const [offset, setOffset] = useState(0)
  const blocked = tab === 'Blocked releases'
  const cache = useQueryClient()
  const path = blocked ? 'blacklist?' : 'unmatched?status=' + tab.toLowerCase() + '&'
  const rows = useQuery({
    queryKey: ['review', path, offset],
    queryFn: ({ signal }) => request<Row[]>(path + 'offset=' + offset, undefined, signal),
  })
  const change = useMutation({
    mutationFn: ({ row, status }: { row: Row; status: string }) =>
      blocked
        ? request('blacklist/' + row.id, undefined, undefined, 'DELETE')
        : request('unmatched/' + row.id, { status }, undefined, 'PUT'),
    onSuccess: () => cache.invalidateQueries({ queryKey: ['review'] }),
  })
  return (
    <section className="activity-panel">
      <div className="subtabs" role="group" aria-label="Review status">
        {['Pending', 'Ignored', 'Matched', 'Blocked releases'].map((name) => (
          <button
            key={name}
            aria-pressed={tab === name}
            onClick={() => {
              select(name)
              setOffset(0)
              change.reset()
            }}
          >
            {name}
          </button>
        ))}
      </div>
      <p className="activity-state">
        {blocked
          ? 'Active blocks prevent grabs with the same title.'
          : 'Review scan records here. Use Imports to link a file to a title.'}
      </p>
      {(rows.error || change.error) && <p role="alert">{(rows.error || change.error)?.message}</p>}
      {rows.isLoading && <p role="status">Loading…</p>}
      {rows.data?.length === 0 && <p>No records here.</p>}
      {rows.data?.map((row) => (
        <div key={row.id} className="activity-row">
          <div className="activity-main">
            <strong>{row.title ?? row.relativePath}</strong>
            <small>
              {row.expiresAt
                ? row.indexer + ' · Expires ' + new Date(row.expiresAt).toLocaleString()
                : row.mediaType}
            </small>
          </div>
          {writable && (
            <button
              disabled={change.isPending}
              onClick={() => {
                if (!blocked || confirm('Allow grabs of “' + row.title + '” again?'))
                  change.mutate({ row, status: tab === 'Pending' ? 'ignored' : 'pending' })
              }}
            >
              {blocked ? 'Unblock' : tab === 'Pending' ? 'Ignore' : 'Reopen'}
            </button>
          )}
        </div>
      ))}
      {(offset > 0 || rows.data?.length === 100) && (
        <div className="activity-pages">
          <button disabled={!offset} onClick={() => setOffset(offset - 100)}>
            Previous
          </button>
          <span>Page {offset / 100 + 1}</span>
          <button disabled={rows.data?.length !== 100} onClick={() => setOffset(offset + 100)}>
            Next
          </button>
        </div>
      )}
    </section>
  )
}
