import { useEffect, useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { Api } from './api'
import { TimeAgo } from './TimeAgo'
import './connections.css'

const endpoint = 'settings/accounts/simkl'
type Status = {
  configured: boolean
  account: { username: string } | null
  checkedAt: number | null
}
type Device = {
  verificationUrl: string
  verificationUrlComplete?: string
  userCode: string
  interval: number
  expiresIn: number
}
type Props = { request: Api; writable: boolean }

export default function Connections({ request, writable }: Props) {
  const { data, error, refetch } = useQuery({
    queryKey: ['simkl-status'],
    queryFn: ({ signal }) => request<Status>(endpoint, undefined, signal),
  })
  const cache = useQueryClient()
  const direct = useQuery({
    queryKey: ['justwatch-enabled'],
    queryFn: ({ signal }) => request<{ enabled: boolean }>('settings/justwatch', undefined, signal),
  })
  const [device, setDevice] = useState<Device | null>(null)
  const [pending, setPending] = useState(false)
  const [message, setMessage] = useState('')
  const [problem, setProblem] = useState('')
  async function run(task: () => Promise<string>) {
    setPending(true)
    setProblem('')
    setMessage('')
    try {
      setMessage(await task())
      await refetch()
    } catch (e) {
      setProblem((e as Error).message)
    } finally {
      setPending(false)
    }
  }
  function configure(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = event.currentTarget
    const clientId = new FormData(form).get('clientId')
    void run(async () => {
      await request(endpoint, { clientId }, undefined, 'PUT')
      form.reset()
      return 'Client ID saved.'
    })
  }
  function start() {
    void run(async () => {
      setDevice(await request<Device>(endpoint + '/device', {}))
      return ''
    })
  }
  function disconnect() {
    if (
      !window.confirm(
        'Disconnect Simkl for this server? The cached Simkl library will be cleared. Imported titles will stay in Hamster.'
      )
    )
      return
    void run(async () => {
      await request(endpoint, undefined, undefined, 'DELETE')
      return 'Disconnected locally. Check Simkl settings to confirm access was revoked.'
    })
  }
  function sync() {
    void run(async () => {
      const result = await request<{ items: number }>(endpoint + '/sync', {})
      return 'Updated ' + result.items + ' titles. Run an import list to add them to Hamster.'
    })
  }
  useEffect(() => {
    if (!device || !writable) return
    const abort = new AbortController()
    let delay = device.interval * 1000
    const expires = Date.now() + device.expiresIn * 1000
    let timer = window.setTimeout(poll, delay)
    async function poll() {
      try {
        if (Date.now() > expires) throw new Error('Code expired. Start again.')
        const result = await request<{ status: string }>(
          endpoint + '/device/poll',
          {},
          abort.signal
        )
        if (abort.signal.aborted) return
        if (result.status === 'authorized') {
          setDevice(null)
          setMessage('Connected. Refresh the watchlist to use it in import lists.')
          await refetch()
        } else if (result.status === 'pending' || result.status === 'slow_down') {
          if (result.status === 'slow_down') delay += 5000
          timer = window.setTimeout(poll, delay)
        } else throw new Error('The sign-in code is no longer valid. Start again.')
      } catch (e) {
        if (!abort.signal.aborted) {
          setDevice(null)
          setProblem((e as Error).message)
        }
      }
    }
    return () => {
      abort.abort()
      window.clearTimeout(timer)
    }
  }, [device, writable, request, refetch])
  return (
    <section className="simkl-connection">
      <h1>Connections</h1>
      <h2>Simkl</h2>
      <p>
        One account is shared across this server. Hamster reads watch history and planned titles.
        Only connect one Hamster installation to this account.
      </p>
      {error && <p role="alert">{error.message}</p>}
      {data?.account ? (
        <div>
          <strong>Connected as {data.account.username}</strong>
          <p>
            {data.checkedAt ? (
              <>
                Watchlist refreshed <TimeAgo date={data.checkedAt} />
              </>
            ) : (
              'No watchlist cached yet.'
            )}
          </p>
          {writable && (
            <div className="simkl-actions">
              <button className="primary" disabled={pending} onClick={sync}>
                Refresh watchlist
              </button>
              <button disabled={pending} onClick={disconnect}>
                Disconnect
              </button>
            </div>
          )}
        </div>
      ) : data && writable ? (
        device ? (
          <div>
            <p>Enter this code on Simkl and approve access. Leave this panel open.</p>
            <code>{device.userCode}</code>
            <div className="simkl-actions">
              <a
                target="_blank"
                rel="noreferrer"
                href={device.verificationUrlComplete || device.verificationUrl}
              >
                Open Simkl ↗
              </a>
              <button onClick={() => setDevice(null)}>Stop checking</button>
            </div>
            <p role="status">Waiting for approval…</p>
          </div>
        ) : (
          <>
            {data.configured && (
              <div>
                <button className="primary" disabled={pending} onClick={start}>
                  Connect Simkl
                </button>
              </div>
            )}
            <details open={!data.configured}>
              <summary>{data.configured ? 'Replace client ID' : 'Set up Simkl'}</summary>
              <p>
                Register an{' '}
                <a href="https://simkl.com/settings/developer" target="_blank" rel="noreferrer">
                  AUTH V2 app ↗
                </a>{' '}
                and paste its client ID below.
              </p>
              <form className="simkl-actions" onSubmit={configure}>
                <input
                  name="clientId"
                  aria-label="Client ID"
                  autoComplete="off"
                  placeholder="Client ID"
                  required
                  maxLength={255}
                />
                <button disabled={pending}>Save client ID</button>
              </form>
            </details>
          </>
        )
      ) : data ? (
        <p>Disconnected · Read only</p>
      ) : null}
      {pending && <p role="status">Working…</p>}
      {message && <p role="status">{message}</p>}
      {problem && <p role="alert">{problem}</p>}
      <h2>JustWatch</h2>
      <p>
        Enable direct offer links for everyone on this server. Hamster will send title searches and
        viewing regions to JustWatch. Unavailable links open the TMDB watch page.
      </p>
      {direct.error && <p role="alert">{direct.error.message}</p>}
      {direct.data && (
        <div>
          <button
            aria-pressed={direct.data.enabled}
            disabled={!writable || pending}
            onClick={() =>
              run(async () => {
                await request(
                  'settings/justwatch',
                  { enabled: !direct.data?.enabled },
                  undefined,
                  'PUT'
                )
                await direct.refetch()
                await cache.invalidateQueries({ queryKey: ['streaming-links'] })
                return 'Link settings saved.'
              })
            }
          >
            {direct.data.enabled ? 'Disable direct links' : 'Enable direct links'}
          </button>
        </div>
      )}
    </section>
  )
}
