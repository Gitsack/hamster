import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Cable, RefreshCw } from 'lucide-react'
import type { Api } from './api'
import { TimeAgo } from './TimeAgo'
import { clientNames } from './labels'
import './search.css'

type Props = { request: Api; writable: boolean }
type Config = {
  configured: boolean
  url: string
  enabled: boolean
  syncCategories: number[] | null
  lastSyncedAt?: string
}
type Connection = { id: string; name: string; type: string }
type Snapshot = {
  added: number
  updated: number
  disabled: number
  indexers: { id: number; name: string; enable: boolean; protocol: string }[]
}

export default function Prowlarr({ request, writable }: Props) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [snapshot, setSnapshot] = useState<Snapshot>()
  const cache = useQueryClient()
  const config = useQuery({
    queryKey: ['admin', 'prowlarr'],
    staleTime: 0,
    queryFn: ({ signal }) => request<Config>('prowlarr', undefined, signal),
  })
  const indexers = useQuery({
    queryKey: ['admin', 'indexers'],
    staleTime: 0,
    queryFn: ({ signal }) => request<Connection[]>('indexers', undefined, signal),
  })
  const clients = useQuery({
    queryKey: ['admin', 'downloadclients'],
    staleTime: 0,
    queryFn: ({ signal }) => request<Connection[]>('downloadclients', undefined, signal),
  })
  const cfg = config.data
  async function action(fn: () => Promise<string>) {
    if (busy || !writable) return
    setBusy(true)
    setError('')
    setNotice('')
    try {
      setNotice(await fn())
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Request failed.')
    } finally {
      setBusy(false)
    }
  }
  async function sync() {
    const data = await request<Snapshot>('prowlarr/sync', {})
    setSnapshot(data)
    await Promise.all([
      config.refetch(),
      cache.invalidateQueries({ queryKey: ['admin', 'indexers'] }),
    ])
    return data.added + ' added · ' + data.updated + ' refreshed · ' + data.disabled + ' disabled'
  }
  return (
    <section className="connections-panel">
      <h2>Prowlarr &amp; connection tests</h2>
      {config.isError && <p role="alert">Couldn’t load Prowlarr settings.</p>}
      {config.isFetching && !cfg && <p role="status">Loading…</p>}
      {cfg && (
        <form
          key={cfg.url + cfg.enabled + cfg.syncCategories}
          onSubmit={(e) => {
            e.preventDefault()
            const form = e.currentTarget
            const data = new FormData(form)
            const categories = String(data.get('categories') || '').trim()
            const syncCategories = categories ? categories.split(/[,\s]+/).map(Number) : []
            void action(async () => {
              if (syncCategories.some((n) => !Number.isInteger(n) || n <= 0))
                throw Error('Use numeric category IDs separated by commas.')
              const saved = await request<Config>(
                'prowlarr',
                {
                  url: data.get('url'),
                  apiKey: data.get('apiKey'),
                  enabled: data.has('enabled'),
                  syncCategories,
                },
                undefined,
                'PUT'
              )
              const key = form.elements.namedItem('apiKey') as HTMLInputElement
              key.value = ''
              cache.setQueryData(['admin', 'prowlarr'], saved)
              setSnapshot(undefined)
              return 'Prowlarr settings saved.'
            })
          }}
        >
          <label>
            Server URL
            <input
              type="url"
              name="url"
              required
              placeholder="http://prowlarr:9696"
              defaultValue={cfg.url}
              disabled={!writable || busy}
            />
          </label>
          <label>
            API key
            <input
              type="password"
              autoComplete="new-password"
              name="apiKey"
              placeholder={cfg.configured ? 'Leave blank to keep saved key' : 'Enter API key'}
              required={!cfg.configured}
              disabled={!writable || busy}
            />
          </label>
          <label>
            Category IDs
            <input
              name="categories"
              placeholder="All categories"
              defaultValue={cfg.syncCategories?.join(', ')}
              disabled={!writable || busy}
            />
          </label>
          <label className="connection-enable">
            <input
              type="checkbox"
              name="enabled"
              defaultChecked={cfg.enabled}
              disabled={!writable || busy}
            />{' '}
            Search via Prowlarr
          </label>
          {writable && (
            <div className="connection-actions">
              <button className="primary" disabled={busy}>
                Save
              </button>
              {cfg.configured && (
                <button
                  type="button"
                  disabled={busy}
                  onClick={() =>
                    void action(async () => {
                      await request('prowlarr/test', {})
                      return 'Prowlarr connected.'
                    })
                  }
                >
                  <Cable />
                  Test saved server
                </button>
              )}
              {cfg.enabled && (
                <button type="button" disabled={busy} onClick={() => void action(sync)}>
                  <RefreshCw />
                  Sync indexers
                </button>
              )}
            </div>
          )}
        </form>
      )}
      {cfg?.lastSyncedAt && (
        <p>
          Last synced <TimeAgo date={cfg.lastSyncedAt} />
        </p>
      )}
      {snapshot && (
        <ul>
          {snapshot.indexers.map((i) => (
            <li key={i.id}>
              {i.name} · {i.protocol}
              {i.enable ? '' : ' · disabled'}
            </li>
          ))}
        </ul>
      )}
      {writable && (
        <form
          className="test-connection"
          onSubmit={(e) => {
            e.preventDefault()
            const [type, id] = String(new FormData(e.currentTarget).get('connection')).split(':')
            void action(async () => {
              await request(type + '/test', { id })
              return 'Connection successful.'
            })
          }}
        >
          <select
            name="connection"
            aria-label="Saved connection"
            required
            defaultValue=""
            disabled={busy}
          >
            <option disabled value="">
              Saved connection
            </option>
            {indexers.data
              ?.filter((i) => i.type === 'newznab')
              .map((i) => (
                <option key={i.id} value={'indexers:' + i.id}>
                  {i.name} · Newznab
                </option>
              ))}
            {clients.data
              ?.filter((i) => i.type !== 'rtorrent')
              .map((i) => (
                <option key={i.id} value={'downloadclients:' + i.id}>
                  {i.name} · {clientNames[i.type] ?? i.type}
                </option>
              ))}
          </select>
          <button disabled={busy}>
            <Cable />
            Test
          </button>
        </form>
      )}
      {(clients.isError || indexers.isError) && (
        <p role="alert">Some saved connections couldn’t be loaded.</p>
      )}
      {error && <p role="alert">{error}</p>}
      {(busy || notice) && <p role="status">{busy ? 'Connecting…' : notice}</p>}
    </section>
  )
}
