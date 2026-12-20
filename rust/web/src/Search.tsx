import { useEffect, useRef, useState } from 'react'
import { Search as Lens, ArrowDownToLine, Check } from 'lucide-react'
import type { Api } from './api'
import type { Target } from './types'
import './search.css'

type Props = { request: Api; writable: boolean; initialQuery?: string; target?: Target }
type Release = {
  title: string
  token: string | null
  indexer: string
  size: number | null
  protocol: 'usenet' | 'torrent'
}
type Result = {
  sources: number
  results: Release[]
  skippedIndexers: string[]
  clients: { id: string; name: string; protocol: string }[]
}

function size(bytes: number | null) {
  if (!bytes || bytes < 0) return '—'
  const unit = Math.min(4, Math.floor(Math.log(bytes) / Math.log(1024)))
  return (
    (bytes / 1024 ** unit).toLocaleString(undefined, { maximumFractionDigits: 1 }) +
    ' ' +
    ['B', 'KiB', 'MiB', 'GiB', 'TiB'][unit]
  )
}

export default function Search({ request, writable, target, initialQuery = '' }: Props) {
  const bindable = target && !['artists', 'authors'].includes(target.section)
  const [link, setLink] = useState(Boolean(bindable))
  const [query, setQuery] = useState(initialQuery)
  const [result, setResult] = useState<Result>()
  const [busy, setBusy] = useState(false)
  const [filter, setFilter] = useState('')
  const [sort, setSort] = useState('')
  const [chosen, setChosen] = useState('')
  const [client, setClient] = useState('')
  const [sending, setSending] = useState(false)
  const [queued, setQueued] = useState<string[]>([])
  const [error, setError] = useState('')
  const task = useRef<AbortController | null>(null)
  useEffect(() => () => task.current?.abort(), [])
  async function search() {
    if (!query.trim() || sending) return
    task.current?.abort()
    const ctrl = new AbortController()
    task.current = ctrl
    setBusy(true)
    setError('')
    setResult(undefined)
    setChosen('')
    setQueued([])
    setFilter('')
    try {
      const data = await request<Result>(
        'indexers/search?q=' + encodeURIComponent(query.trim()),
        undefined,
        ctrl.signal
      )
      if (!ctrl.signal.aborted) setResult(data)
    } catch (e) {
      if (!ctrl.signal.aborted) setError(e instanceof Error ? e.message : 'Search unavailable')
    } finally {
      if (!ctrl.signal.aborted) setBusy(false)
    }
  }
  async function grab() {
    if (!chosen || !client || sending || !writable) return
    setSending(true)
    setError('')
    try {
      await request('queue/grab', {
        token: chosen,
        downloadClientId: client,
        target: link && bindable ? target : undefined,
      })
      setQueued((items) => [...items, chosen])
      setChosen('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Check the download client before retrying.')
      setChosen('')
    } finally {
      setSending(false)
    }
  }
  const releases = result?.results.filter((r) => !filter || r.protocol === filter) ?? []
  if (sort) releases.sort((a, b) => ((a.size ?? 0) - (b.size ?? 0)) * (sort === 'small' ? 1 : -1))
  return (
    <section className="release-view">
      <h2>Find a release</h2>
      <form
        onSubmit={(e) => {
          e.preventDefault()
          void search()
        }}
      >
        <input
          aria-label="Release name"
          type="search"
          autoFocus
          maxLength={256}
          placeholder="Title, artist or release name"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <button className="primary" disabled={!query.trim() || busy || sending}>
          <Lens />
          {busy ? 'Searching…' : 'Search'}
        </button>
      </form>
      {writable && bindable && (
        <label className="release-link">
          <input
            type="checkbox"
            checked={link}
            disabled={sending}
            onChange={(e) => setLink(e.target.checked)}
          />{' '}
          Link downloads to {initialQuery || 'this library item'}
        </label>
      )}
      {!result && !busy && !error && (
        <p>Search your enabled indexers. Add or edit connections in Settings.</p>
      )}
      {error && <p role="alert">{error}</p>}
      {result && (
        <>
          {!result.sources ? (
            <p>No active search indexers. Enable one in Settings.</p>
          ) : (
            <>
              {result.skippedIndexers.length > 0 && (
                <p role="status">Unavailable · {result.skippedIndexers.join(', ')}</p>
              )}
              <div className="release-filters">
                <strong role="status">
                  {releases.length} {releases.length === 1 ? 'release' : 'releases'}
                </strong>
                <select
                  aria-label="Protocol"
                  disabled={sending}
                  value={filter}
                  onChange={(e) => {
                    setFilter(e.target.value)
                    setChosen('')
                  }}
                >
                  <option value="">All protocols</option>
                  <option value="usenet">Usenet</option>
                  <option value="torrent">Torrent</option>
                </select>
                <select
                  aria-label="Sort releases"
                  value={sort}
                  onChange={(e) => setSort(e.target.value)}
                >
                  <option value="">Indexer order</option>
                  <option value="small">Smallest first</option>
                  <option value="large">Largest first</option>
                </select>
              </div>
              {!releases.length && <p>Try a shorter title or a different protocol.</p>}
              {releases.map((r, i) => {
                const clients = result.clients.filter((c) => c.protocol === r.protocol)
                const token = r.token
                return (
                  <div key={token ?? i} className="release-item">
                    <div>
                      <strong>{r.title}</strong>
                      <p>
                        {r.indexer} · {r.protocol === 'usenet' ? 'Usenet' : 'Torrent'} ·{' '}
                        {size(r.size)}
                      </p>
                    </div>
                    {!writable ? null : !token ? (
                      <small>External link</small>
                    ) : queued.includes(token) ? (
                      <span role="status">
                        <Check />
                        Queued
                      </span>
                    ) : !clients.length ? (
                      <small>No matching client</small>
                    ) : chosen === token ? (
                      <div className="release-confirm">
                        <select
                          disabled={sending}
                          aria-label="Download client"
                          value={client}
                          onChange={(e) => setClient(e.target.value)}
                        >
                          {clients.map((c) => (
                            <option key={c.id} value={c.id}>
                              {c.name}
                            </option>
                          ))}
                        </select>
                        <button disabled={sending} onClick={() => setChosen('')}>
                          Cancel
                        </button>
                        <button className="primary" disabled={sending} onClick={grab}>
                          {sending ? 'Sending…' : 'Add to queue'}
                        </button>
                      </div>
                    ) : (
                      <button
                        aria-label={'Download ' + r.title}
                        disabled={sending}
                        onClick={() => {
                          setChosen(token)
                          setClient(clients[0].id)
                          setError('')
                        }}
                      >
                        <ArrowDownToLine />
                        Download
                      </button>
                    )}
                  </div>
                )
              })}
            </>
          )}
        </>
      )}
    </section>
  )
}
