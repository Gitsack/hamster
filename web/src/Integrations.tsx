import { useState, type FormEvent } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Plus, ChevronRight } from 'lucide-react'
import type { Api } from './api'
import { formatDate } from './formatDate'
import { PushServer } from './PushSettings'
import './integrations.css'

const tabs = { webhooks: 'Webhooks', notifications: 'Notifications', mediaservers: 'Media servers' }
type Resource = keyof typeof tabs
type RecordData = {
  id?: string
  name: string
  enabled: boolean
  type?: string
  method?: string
  events?: string[]
  host?: string
  port?: number
  useSsl?: boolean
  librarySections?: string[]
}
type History = { id: string; name: string; eventType: string; createdAt: string; success: boolean }
type Props = { request: Api; writable: boolean; jobs: boolean }
const events = [
  'grab',
  'download.completed',
  'import.completed',
  'import.failed',
  'upgrade',
  'rename',
  'delete',
  'health.issue',
  'health.restored',
  'problem.reported',
]
const providers: Record<string, string[]> = {
  discord: ['webhookUrl'],
  slack: ['webhookUrl'],
  gotify: ['serverUrl', 'appToken'],
  ntfy: ['serverUrl', 'topic', 'username', 'password'],
  telegram: ['botToken', 'chatId'],
  pushover: ['apiToken', 'userKey'],
}
const fields: Record<string, string> = {
  webhookUrl: 'Webhook URL',
  appToken: 'App token',
  serverUrl: 'Server URL',
  topic: 'Topic',
  botToken: 'Bot token',
  chatId: 'Chat ID',
  apiToken: 'API token',
  userKey: 'User key',
  username: 'Username',
  password: 'Password',
}
export default function Integrations(props: Props) {
  const tab = location.hash.split('?')[0].split('/')[3]
  const page: Resource = tab === 'notifications' || tab === 'mediaservers' ? tab : 'webhooks'
  return (
    <section className="integration-view">
      <h2>Integrations</h2>
      <nav aria-label="Integration type">
        {(Object.keys(tabs) as Resource[]).map((t) => (
          <button
            key={t}
            aria-pressed={page === t}
            onClick={() => {
              location.hash = '/tools/integrations/' + t
            }}
          >
            {tabs[t]}
          </button>
        ))}
      </nav>
      {page === 'notifications' && <PushServer {...props} />}
      <Panel key={page} page={page} {...props} />
    </section>
  )
}

function Panel({ page, request, writable }: Omit<Props, 'jobs'> & { page: Resource }) {
  const servers = page === 'mediaservers'
  const hooks = page === 'webhooks'
  const [edit, setEdit] = useState<RecordData>()
  const [type, setType] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const rows = useQuery({
    queryKey: ['integrations', page],
    queryFn: ({ signal }) => request<RecordData[]>(page, undefined, signal),
    staleTime: 0,
  })
  const log = useQuery({
    queryKey: ['integrations', page, 'history'],
    queryFn: ({ signal }) => request<History[]>(page + '/history', undefined, signal),
    enabled: !servers,
    staleTime: 0,
  })
  function choose(item?: RecordData) {
    setEdit(item)
    setType(item?.type ?? (servers ? 'jellyfin' : 'discord'))
    setError('')
    setNotice('')
  }
  async function action(run: () => Promise<string>) {
    if (!writable || busy) return
    setBusy(true)
    setError('')
    setNotice('')
    try {
      setNotice(await run())
      await rows.refetch()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Request failed.')
    } finally {
      if (!servers) void log.refetch()
      setBusy(false)
    }
  }
  function save(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    if (!edit) return
    const form = new FormData(e.currentTarget)
    const val = (name: string) => String(form.get(name) || '').trim()
    void action(async () => {
      const body: Record<string, unknown> = { name: val('name'), enabled: form.has('enabled') }
      if (!servers) body.events = form.getAll('event')
      if (hooks) {
        body.method = val('method')
        if (val('url')) body.url = val('url')
        if (val('headers')) {
          try {
            body.headers = JSON.parse(val('headers'))
          } catch {
            throw Error('Use a JSON object for headers.')
          }
        }
        if (val('payloadTemplate')) body.payloadTemplate = val('payloadTemplate')
      } else if (servers) {
        Object.assign(body, {
          type,
          host: val('host'),
          port: Number(val('port')),
          useSsl: form.has('ssl'),
          apiKey: val('apiKey'),
        })
        if (type === 'plex')
          body.librarySections = val('sections')
            .split(/[,\s]+/)
            .filter(Boolean)
      } else {
        body.type = type
        const entries = (providers[type] ?? []).map((k) => [k, val(k)]).filter(([, v]) => v)
        if (entries.length) body.settings = Object.fromEntries(entries)
      }
      await request(
        edit.id ? page + '/' + edit.id : page,
        body,
        undefined,
        edit.id ? 'PUT' : 'POST'
      )
      choose()
      return 'Connection saved.'
    })
  }
  function run(row: RecordData, mode: 'test' | 'refresh' | 'delete') {
    if (
      !window.confirm(
        mode === 'delete'
          ? 'Remove ' + row.name + ' and its delivery history?'
          : mode === 'refresh'
            ? 'Start a library refresh on ' + row.name + '?'
            : servers
              ? 'Check the connection to ' + row.name + '?'
              : 'Send a test message to ' + row.name + '?'
      )
    )
      return
    void action(async () => {
      const path = page + '/' + row.id
      if (mode === 'delete') {
        await request(path, undefined, undefined, 'DELETE')
        choose()
        return 'Connection removed.'
      }
      await request(path + '/' + mode, {})
      return mode === 'refresh'
        ? 'Refresh requested.'
        : servers
          ? 'Connection successful.'
          : 'Test delivered.'
    })
  }
  const unsupported = page === 'notifications' && !providers[type]
  return (
    <>
      {error && <p role="alert">{error}</p>}
      {notice && <p role="status">{notice}</p>}
      {rows.isError && <p role="alert">Couldn’t load connections.</p>}
      {rows.isPending && <p>Loading…</p>}
      {edit ? (
        <form onSubmit={save} autoComplete="off">
          <h2>{edit.id ? edit.name : 'New connection'}</h2>
          <fieldset disabled={busy || !writable}>
            <label>
              Name
              <input name="name" required maxLength={255} defaultValue={edit.name} />
            </label>
            {!hooks && (
              <label>
                Type
                <select value={type} onChange={(e) => setType(e.target.value)} disabled={!!edit.id}>
                  {(servers
                    ? ['jellyfin', 'emby', 'plex']
                    : unsupported
                      ? [type]
                      : Object.keys(providers)
                  ).map((i) => (
                    <option key={i}>{i}</option>
                  ))}
                </select>
              </label>
            )}
            {hooks && (
              <>
                <label>
                  Method
                  <select name="method" defaultValue={edit.method ?? 'POST'}>
                    {['POST', 'GET', 'PUT', 'PATCH'].map((i) => (
                      <option key={i}>{i}</option>
                    ))}
                  </select>
                </label>
                <label className="full">
                  Webhook URL
                  <input
                    type="password"
                    autoComplete="new-password"
                    name="url"
                    required={!edit.id}
                    placeholder={edit.id ? 'Leave blank to keep saved URL' : 'https://…'}
                  />
                </label>
                <label>
                  Headers (JSON)
                  <input
                    name="headers"
                    type="password"
                    autoComplete="new-password"
                    placeholder="Optional"
                  />
                </label>
                <label>
                  Payload template
                  <input
                    name="payloadTemplate"
                    type="password"
                    autoComplete="new-password"
                    placeholder="Default JSON"
                  />
                </label>
                {edit.id && (
                  <p className="full">
                    Changing the URL clears saved headers and the template. Re-enter both if needed.
                  </p>
                )}
              </>
            )}
            {servers && (
              <>
                <label>
                  Hostname
                  <input required name="host" defaultValue={edit.host} />
                </label>
                <label>
                  Port
                  <input
                    key={type}
                    required
                    type="number"
                    min={1}
                    max={65535}
                    name="port"
                    defaultValue={edit.port ?? (type === 'plex' ? 32400 : 8096)}
                  />
                </label>
                <label>
                  API key
                  <input
                    required={!edit.id}
                    type="password"
                    autoComplete="new-password"
                    name="apiKey"
                    placeholder={edit.id ? 'Keep saved key' : ''}
                  />
                </label>
                <label className="check">
                  <input name="ssl" type="checkbox" defaultChecked={edit.useSsl} />
                  Use HTTPS
                </label>
                {type === 'plex' && (
                  <label className="full">
                    Section IDs
                    <input
                      name="sections"
                      defaultValue={edit.librarySections?.join(', ')}
                      placeholder="All sections"
                    />
                  </label>
                )}
              </>
            )}
            {page === 'notifications' && (
              <>
                {unsupported ? (
                  <p className="full">
                    This provider remains stored. Delivery is unavailable here.
                  </p>
                ) : (
                  edit.id && (
                    <p className="full">
                      Leave connection fields blank to retain settings. To replace credentials,
                      enter the complete configuration.
                    </p>
                  )
                )}
                {(providers[type] ?? []).map((k) => (
                  <label key={type + k}>
                    {fields[k]}
                    <input name={k} type="password" autoComplete="new-password" />
                  </label>
                ))}
              </>
            )}
            <label className="check full">
              <input name="enabled" type="checkbox" defaultChecked={edit.enabled} />
              Enabled
            </label>
            {!servers && (
              <div className="integration-events full">
                {events.map((ev) => (
                  <label key={ev} className="check">
                    <input
                      name="event"
                      type="checkbox"
                      value={ev}
                      defaultChecked={edit.events?.includes(ev)}
                    />
                    {ev.replace('.', ' ')}
                  </label>
                ))}
              </div>
            )}
          </fieldset>
          <div className="integration-actions">
            {writable && edit.id && (
              <button
                type="button"
                className="remove"
                disabled={busy}
                onClick={() => run(edit, 'delete')}
              >
                Remove
              </button>
            )}
            <button type="button" disabled={busy} onClick={() => choose()}>
              Back
            </button>
            {writable && (
              <button className="primary" disabled={busy}>
                Save
              </button>
            )}
          </div>
        </form>
      ) : (
        <>
          <div className="integration-actions">
            <p>{rows.data?.length ?? 0} configured</p>
            {writable && (
              <button
                disabled={busy}
                onClick={() =>
                  choose({
                    name: '',
                    enabled: false,
                    events: ['import.completed', 'import.failed'],
                  })
                }
              >
                <Plus />
                Add
              </button>
            )}
          </div>
          {rows.data?.map((row) => (
            <div key={row.id} className="integration-row">
              <button className="integration-name" disabled={busy} onClick={() => choose(row)}>
                <span>
                  {row.name}
                  <small>
                    {row.type ?? row.method} · {row.enabled ? 'Enabled' : 'Disabled'}
                  </small>
                </span>
                <ChevronRight />
              </button>
              {writable && (page !== 'notifications' || providers[row.type ?? '']) && (
                <button disabled={busy} onClick={() => run(row, 'test')}>
                  {servers ? 'Test' : 'Send test'}
                </button>
              )}
              {writable && servers && (
                <button disabled={busy} onClick={() => run(row, 'refresh')}>
                  Refresh
                </button>
              )}
            </div>
          ))}
          {!servers && (
            <>
              <h2>Recent deliveries</h2>
              {writable && !!log.data?.length && (
                <button
                  disabled={busy}
                  onClick={() => {
                    if (
                      confirm(
                        'Permanently clear all ' +
                          (hooks ? 'webhook' : 'notification') +
                          ' delivery records, including older entries?'
                      )
                    )
                      void action(async () => {
                        const result = await request<{ deleted: number }>(
                          page + '/history',
                          { confirm: 'clear-history' },
                          undefined,
                          'DELETE'
                        )
                        return 'Cleared ' + result.deleted + ' delivery records.'
                      })
                  }}
                >
                  Clear history
                </button>
              )}
              {log.isError ? (
                <p role="alert">History unavailable.</p>
              ) : !log.data?.length ? (
                <p>No deliveries recorded.</p>
              ) : (
                log.data.map((h) => (
                  <div key={h.id} className="integration-row">
                    <span>
                      {h.name} · {h.eventType}
                      <small>{formatDate(h.createdAt, 'long')}</small>
                    </span>
                    <strong className={h.success ? 'ok' : 'fail'}>
                      {h.success ? 'Delivered' : 'Failed'}
                    </strong>
                  </div>
                ))
              )}
            </>
          )}
        </>
      )}
    </>
  )
}
