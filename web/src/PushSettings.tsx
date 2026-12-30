import { useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Bell, BellOff } from 'lucide-react'
import type { Api } from './api'
import type { User } from './types'
import {
  browserNow,
  checkPush,
  NoPushService,
  obstacle,
  showPushTitles,
  testPush,
  turnOffPush,
  turnOnPush,
} from './push'
import './push-settings.css'

const reasons = {
  'insecure': 'Browsers only allow notifications when Hamster is opened over HTTPS.',
  'home-screen':
    'On iPhone and iPad, first add Hamster to the Home Screen (Share → Add to Home Screen) and open it from there.',
  'unsupported': 'This browser does not support notifications.',
  'blocked':
    'Notifications are blocked for this site. Allow them in the browser’s site settings, then come back.',
}

/** Turns push messages on for this browser only. */
export function PushSettings({
  request,
  user,
  writable,
}: {
  request: Api
  user: User
  writable: boolean
}) {
  const cache = useQueryClient()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const allowed = !user.localAccess && writable
  const server = useQuery({
    queryKey: ['push', user.id, 'server'],
    enabled: allowed,
    queryFn: ({ signal }) => request<{ key: string | null }>('me/push', undefined, signal),
  })
  const blocked = obstacle(browserNow())
  const device = useQuery({
    queryKey: ['push', user.id, 'device'],
    enabled: allowed && !!server.data?.key && !blocked,
    queryFn: () => checkPush(request),
  })
  async function run(action: () => Promise<string>) {
    setBusy(true)
    setError('')
    setNotice('')
    try {
      setNotice(await action())
    } catch (e) {
      setError(e instanceof Error ? e.message : 'That didn’t work. Try again.')
    } finally {
      await cache.invalidateQueries({ queryKey: ['push', user.id] })
      setBusy(false)
    }
  }
  function retry() {
    setError('')
    setNotice('')
    void cache.invalidateQueries({ queryKey: ['push', user.id] })
  }
  const failed = server.error ?? device.error
  const checking = server.isFetching || device.isFetching
  const on = device.data?.active
  // Nothing arrives on this device, or something about it just failed.
  let elsewhere = !!error
  let body
  if (user.localAccess)
    body = (
      <p>
        Local access is shared by everyone on this network. Sign in with a password to get your own
        notifications.
      </p>
    )
  else if (!writable) {
    elsewhere = true
    body = <p>Not available while Hamster is read only.</p>
  } else if (failed) {
    elsewhere = true
    body = (
      <p role="alert">
        {checking
          ? 'Trying again…'
          : failed instanceof NoPushService
            ? failed.message
            : 'Couldn’t check notifications.'}{' '}
        <button aria-disabled={checking} onClick={() => !checking && retry()}>
          Retry
        </button>
      </p>
    )
  } else if (!server.data) body = <p>Checking…</p>
  else if (!server.data.key) {
    elsewhere = true
    body = (
      <p>
        Notifications are turned off on this server.{' '}
        {user.isAdmin ? (
          <a href="#/tools/integrations/notifications">Turn them on in Settings</a>
        ) : (
          'An administrator can turn them on.'
        )}
      </p>
    )
  } else if (blocked) {
    elsewhere = true
    body = <p>{reasons[blocked]}</p>
  } else if (!device.data) body = <p>Checking…</p>
  else if (!on)
    body = (
      <>
        <p>
          Get a message on this device when something you asked for is ready or declined. Messages
          travel encrypted through your browser’s push service. They don’t name the title unless you
          choose that, and signing out turns them off.
        </p>
        <div className="push-actions">
          <button
            className="primary"
            disabled={busy}
            onClick={() =>
              void run(async () => {
                if (await turnOnPush(request, server.data.key!))
                  return 'Notifications are on for this device.'
                throw new Error('The browser did not allow notifications.')
              })
            }
          >
            <Bell />
            Turn on for this device
          </button>
        </div>
      </>
    )
  else
    body = (
      <>
        <p>On for this device. Signing out turns them off.</p>
        <label className="push-choice">
          <input
            type="checkbox"
            checked={device.data.showTitles}
            disabled={busy}
            onChange={(e) => {
              const show = e.target.checked
              void run(async () => {
                await showPushTitles(request, show)
                return show ? 'Messages now name the title.' : 'Messages no longer name the title.'
              })
            }}
          />
          <span>
            Show titles
            <small>Anyone who sees your lock screen can read them.</small>
          </span>
        </label>
        <div className="push-actions">
          <button
            disabled={busy}
            onClick={() =>
              void run(async () => {
                await testPush(request)
                return 'Test sent. It should appear in a few seconds.'
              })
            }
          >
            Send a test
          </button>
          <button
            disabled={busy}
            onClick={() =>
              void run(async () => {
                await turnOffPush(request)
                return 'Notifications are off for this device.'
              })
            }
          >
            <BellOff />
            Turn off
          </button>
        </div>
      </>
    )
  return (
    <section className="push-settings" aria-labelledby="push-settings">
      <h2 id="push-settings">Notifications on this device</h2>
      {body}
      {notice && <p role="status">{notice}</p>}
      {error && !failed && <p role="alert">{error}</p>}
      {elsewhere && (
        <p>
          You always find answers on your <a href="#/tools/overview">dashboard</a> under “Your
          requests”, and in <a href="#/requests">My requests</a>.
        </p>
      )}
    </section>
  )
}

/** The server's switch, for administrators. */
export function PushServer({
  request,
  writable,
  jobs,
}: {
  request: Api
  writable: boolean
  jobs: boolean
}) {
  type Setting = { enabled: boolean; contact: string }
  const cache = useQueryClient()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const setting = useQuery({
    queryKey: ['push', 'setting'],
    queryFn: ({ signal }) => request<Setting>('settings/push', undefined, signal),
  })
  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = new FormData(event.currentTarget)
    setBusy(true)
    setError('')
    setNotice('')
    try {
      const body = { enabled: form.has('enabled'), contact: String(form.get('contact')).trim() }
      const saved = await request<Setting>('settings/push', body, undefined, 'PUT')
      cache.setQueryData(['push', 'setting'], saved)
      void cache.invalidateQueries({ queryKey: ['push'] })
      setNotice(
        saved.enabled
          ? 'Saved. Everyone can now turn notifications on in their profile.'
          : 'Saved. No push messages are sent.'
      )
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Couldn’t save. Try again.')
    } finally {
      setBusy(false)
    }
  }
  if (setting.error)
    return (
      <p role="alert">
        Couldn’t load personal notifications.{' '}
        <button onClick={() => void setting.refetch()}>Retry</button>
      </p>
    )
  if (!setting.data) return null
  return (
    <section className="push-server" aria-labelledby="push-server">
      <h2 id="push-server">Personal notifications</h2>
      <p>
        Lets people get a push message in their own browser when a request is answered. Each person
        decides for each device in their profile. The connections below are for the whole server.
      </p>
      {!jobs && (
        <p role="note">Background jobs are off, so Hamster sends nothing until HAMSTER_JOBS is on.</p>
      )}
      <form onSubmit={save}>
        <fieldset disabled={busy || !writable}>
          <label className="push-choice full">
            <input type="checkbox" name="enabled" defaultChecked={setting.data.enabled} />
            <span>Allow push notifications</span>
          </label>
          <label className="full">
            Contact for push services
            <input
              name="contact"
              maxLength={255}
              placeholder="https://hamster.example.com or mailto:you@example.com"
              defaultValue={
                setting.data.contact || (location.protocol === 'https:' ? location.origin : '')
              }
            />
            <small>
              Google, Apple, Mozilla and Microsoft require one. It goes to them with each message.
            </small>
          </label>
          <button className="primary">{busy ? 'Saving…' : 'Save'}</button>
        </fieldset>
      </form>
      {notice && <p role="status">{notice}</p>}
      {error && <p role="alert">{error}</p>}
    </section>
  )
}
