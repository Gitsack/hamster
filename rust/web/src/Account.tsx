import { useState, type FormEvent } from 'react'
import { useQuery } from '@tanstack/react-query'
import type { Api } from './api'
import type { User } from './types'
import './account.css'

type Props = { user: User; request: Api; writable: boolean }
type Profile = User & { librarySorts: Record<string, string> }
const views = {
  movies: 'Movies',
  tv: 'TV shows',
  albums: 'Albums',
  music: 'Artists',
  books: 'Books',
  authors: 'Authors',
}
const orders = {
  'Name (A–Z)': 'Title A–Z',
  'Recently Added': 'Added recently',
  'Newest Year': 'Release year',
  'Highest Rated': 'Top rated',
}
function errorMessage(e: unknown) {
  return e instanceof Error ? e.message : 'Unable to update account.'
}

export default function Account({ request, writable, user }: Props) {
  const profile = useQuery({
    queryKey: ['profile', user.id],
    queryFn: ({ signal }) => request<Profile>('user/profile', undefined, signal),
  })
  if (profile.isError)
    return (
      <p role="alert">
        {profile.error.message} <button onClick={() => profile.refetch()}>Retry</button>
      </p>
    )
  if (!profile.data) return <p>Loading account…</p>
  return (
    <section className="account-panel">
      <h1>Account</h1>
      <p>
        {user.email} · {user.isAdmin ? 'Administrator' : 'Member'}
        {writable ? '' : ' · Read only'}
      </p>
      <ProfileForm
        request={request}
        writable={writable}
        profile={profile.data}
        refresh={() => profile.refetch()}
      />
      <ApiKeys request={request} writable={writable} user={user} />
      {writable && <PasswordForm request={request} />}
    </section>
  )
}

function ProfileForm({
  request,
  profile,
  writable,
  refresh,
}: {
  request: Api
  profile: Profile
  writable: boolean
  refresh: () => Promise<unknown>
}) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [saved, setSaved] = useState(false)
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = new FormData(event.currentTarget)
    const librarySorts = Object.fromEntries(
      Object.keys(views)
        .filter((k) => form.get(k) !== (profile.librarySorts[k] ?? 'Name (A–Z)'))
        .map((k) => [k, form.get(k)])
    )
    setError('')
    setBusy(true)
    setSaved(false)
    try {
      await request(
        'user/profile',
        { fullName: form.get('fullName'), librarySorts },
        undefined,
        'PUT'
      )
      await refresh()
      setSaved(true)
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }
  return (
    <form onSubmit={submit} onChange={() => setSaved(false)}>
      <fieldset disabled={busy || !writable}>
        <label>
          Display name
          <input
            name="fullName"
            autoComplete="name"
            maxLength={255}
            defaultValue={profile.fullName ?? ''}
          />
        </label>
        <h2>Default sorting</h2>
        <div className="account-sorts">
          {Object.entries(views).map(([view, label]) => {
            const current = profile.librarySorts[view] ?? 'Name (A–Z)'
            const options = Object.entries(orders).filter(
              ([k]) =>
                k === current ||
                ((k !== 'Highest Rated' || ['movies', 'tv'].includes(view)) &&
                  (k !== 'Newest Year' || !['music', 'authors'].includes(view)))
            )
            return (
              <label key={view}>
                {label}
                <select name={view} defaultValue={current}>
                  {!Object.hasOwn(orders, current) && (
                    <option value={current}>{current} (legacy)</option>
                  )}
                  {options.map(([value, name]) => (
                    <option key={value} value={value}>
                      {name}
                    </option>
                  ))}
                </select>
              </label>
            )
          })}
        </div>
        {error && <p role="alert">{error}</p>}
        {writable && (
          <div>
            <button className="primary" type="submit">
              {busy ? 'Saving…' : 'Save preferences'}
            </button>
            {saved && <span role="status">Saved</span>}
          </div>
        )}
      </fieldset>
    </form>
  )
}

function PasswordForm({ request }: { request: Api }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = new FormData(event.currentTarget)
    if (form.get('newPassword') !== form.get('confirmation')) {
      setError('New passwords do not match.')
      return
    }
    setError('')
    setBusy(true)
    try {
      await request(
        'user/password',
        { currentPassword: form.get('currentPassword'), newPassword: form.get('newPassword') },
        undefined,
        'PUT'
      )
      await request('logout', {}).catch(() => {})
      window.location.reload()
    } catch (e) {
      setError(errorMessage(e))
      setBusy(false)
    }
  }
  return (
    <form onSubmit={submit}>
      <h2>Change password</h2>
      <p>Use at least 12 characters. You’ll be signed out on all devices.</p>
      <fieldset disabled={busy}>
        <label>
          Current password
          <input type="password" autoComplete="current-password" name="currentPassword" required />
        </label>
        <div className="account-sorts">
          <label>
            New password
            <input
              type="password"
              autoComplete="new-password"
              name="newPassword"
              required
              minLength={12}
              maxLength={1024}
            />
          </label>
          <label>
            Confirm password
            <input
              type="password"
              autoComplete="new-password"
              name="confirmation"
              required
              minLength={12}
            />
          </label>
        </div>
        {error && <p role="alert">{error}</p>}
        <div>
          <button type="submit">{busy ? 'Updating…' : 'Change password and sign out'}</button>
        </div>
      </fieldset>
    </form>
  )
}

type KeyInfo = { id: string; name: string; keyPrefix: string; legacy: boolean }
function ApiKeys({ request, writable, user }: Props) {
  const keys = useQuery({
    queryKey: ['apikeys', user.id],
    queryFn: ({ signal }) => request<KeyInfo[]>('apikeys', undefined, signal),
  })
  const [secret, setSecret] = useState('')
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [copied, setCopied] = useState(false)
  async function create(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const form = event.currentTarget
    setBusy(true)
    setError('')
    setCopied(false)
    try {
      const data = await request<{ key: string }>('apikeys', {
        name: new FormData(form).get('name'),
      })
      setSecret(data.key)
      form.reset()
      await keys.refetch()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }
  async function revoke(key: KeyInfo) {
    if (
      !window.confirm(
        'Revoke “' + key.name + '”? Connected applications using this key will lose access.'
      )
    )
      return
    setError('')
    setBusy(true)
    try {
      await request('apikeys/' + key.id, undefined, undefined, 'DELETE')
      await keys.refetch()
    } catch (e) {
      setError(errorMessage(e))
    } finally {
      setBusy(false)
    }
  }
  return (
    <section className="account-keys">
      <h2>API keys</h2>
      <p>
        Send the key in the <code>X-Api-Key</code> header to read library metadata and artwork.
        Legacy keys may have broader access on Adonis servers.
      </p>
      {keys.isError && <p role="alert">{keys.error.message}</p>}
      {keys.data?.map((key) => (
        <div className="account-key" key={key.id}>
          <strong>{key.name}</strong>
          <code>{key.keyPrefix}</code>
          {key.legacy && <small>Legacy</small>}
          {writable && (
            <button type="button" disabled={busy || !!secret} onClick={() => revoke(key)}>
              Revoke
            </button>
          )}
        </div>
      ))}
      {writable &&
        (secret ? (
          <div className="key-result">
            <label>
              Save this key now. It will only be shown once.
              <input readOnly value={secret} onFocus={(e) => e.target.select()} />
            </label>
            <button
              type="button"
              onClick={async () => {
                try {
                  await navigator.clipboard.writeText(secret)
                  setCopied(true)
                  setError('')
                } catch {
                  setError('Select the key and copy it manually.')
                }
              }}
            >
              {copied ? 'Copied' : 'Copy key'}
            </button>
            <button
              type="button"
              onClick={() => {
                setSecret('')
                setError('')
              }}
            >
              Done
            </button>
          </div>
        ) : (
          <form onSubmit={create}>
            <input
              name="name"
              aria-label="Key name"
              placeholder="Key name"
              required
              maxLength={255}
              disabled={busy}
            />
            <button disabled={busy || (keys.data?.filter((k) => !k.legacy).length ?? 0) >= 32}>
              Create key
            </button>
          </form>
        ))}
      {error && <p role="alert">{error}</p>}
    </section>
  )
}
