import { useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { Api } from './api'
import { quotaText, type SubtitleQuota } from './subtitleTracks'

type Service = {
  id: string
  name: string
  account: string
  fields: { name: string; label: string; secret: boolean }[]
}
type Config = { provider: string | null; members: boolean; saved: string[]; providers: Service[] }
const path = 'settings/subtitle-provider'

/** Off until an administrator saves an account. Hidden when this build has no provider. */
export function SubtitleProvider({ request, writable }: { request: Api; writable: boolean }) {
  const cache = useQueryClient()
  const query = useQuery({
    queryKey: ['subtitle-provider'],
    queryFn: ({ signal }) => request<Config>(path, undefined, signal),
    staleTime: 0,
  })
  const [chosen, choose] = useState<string>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const config = query.data
  if (query.isError) return <p role="alert">{query.error.message}</p>
  if (!config?.providers.length) return null
  const id = chosen ?? config.provider ?? ''
  const service = config.providers.find((s) => s.id === id)
  async function run(work: () => Promise<string>) {
    setBusy(true)
    setError('')
    setNotice('')
    try {
      setNotice(await work())
    } catch (e) {
      setError((e as Error).message)
    } finally {
      choose(undefined)
      await query.refetch()
      void cache.invalidateQueries({ queryKey: ['subtitle-options'] })
      void cache.invalidateQueries({ queryKey: ['subtitle-search'] })
      setBusy(false)
    }
  }
  async function check() {
    const { quota } = await request<{ quota: SubtitleQuota | null }>(path + '/test', {})
    return ['Connected', quotaText(quota)].filter(Boolean).join('. ') + '.'
  }
  function save(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const form = new FormData(e.currentTarget)
    void run(async () => {
      if (!service) {
        await request(path, undefined, undefined, 'DELETE')
        return 'Subtitle provider removed.'
      }
      const credentials = Object.fromEntries(
        service.fields.map(({ name }) => [name, String(form.get('credential-' + name) ?? '')])
      )
      await request(
        path,
        { provider: service.id, credentials, members: form.has('members') },
        undefined,
        'PUT'
      )
      return check()
    })
  }
  return (
    <form key={id + config.saved.join()} onSubmit={save} aria-label="Subtitle provider">
      <h2>Subtitle provider</h2>
      <p>
        Search for subtitles from a title’s details or the player. A search sends the title or its
        IDs, the languages and a fingerprint of the file to the provider. Nothing is downloaded by
        itself.
      </p>
      <fieldset disabled={busy || !writable}>
        <label>
          Provider
          <select value={id} onChange={(e) => choose(e.target.value)}>
            <option value="">Off</option>
            {config.providers.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
        </label>
        {service && (
          <p>
            Needs your own free account and API key.{' '}
            <a href={service.account} target="_blank" rel="noreferrer">
              Get them from {service.name}
            </a>
            . Everyone here shares the daily downloads of that account.
          </p>
        )}
        {service?.fields.map((field) => {
          const kept = config.provider === service.id && config.saved.includes(field.name)
          return (
            <label key={field.name}>
              {field.label}
              <input
                name={'credential-' + field.name}
                type={field.secret ? 'password' : 'text'}
                autoComplete={field.secret ? 'new-password' : 'off'}
                maxLength={255}
                required={!kept}
                placeholder={kept ? 'Leave blank to keep the current one' : undefined}
              />
            </label>
          )
        })}
        {service && (
          <label className="hls-enabled">
            <input name="members" type="checkbox" defaultChecked={config.members} />
            Let everyone add subtitles, not only administrators
          </label>
        )}
      </fieldset>
      {writable && (
        <div>
          {config.provider && !chosen && (
            <button type="button" disabled={busy} onClick={() => void run(check)}>
              Test connection
            </button>
          )}
          <button disabled={busy}>Save provider</button>
        </div>
      )}
      {busy && <p role="status">Working…</p>}
      {notice && <p role="status">{notice}</p>}
      {error && <p role="alert">{error}</p>}
    </form>
  )
}
