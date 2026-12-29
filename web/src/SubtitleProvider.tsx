import { useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { Api } from './api'

type Config = {
  service: { name: string; url: string } | null
  enabled: boolean
  members: boolean
}
const path = 'settings/subtitle-provider'

/** Off until an administrator turns it on. Hidden when this build has no application key. */
export function SubtitleProvider({ request, writable }: { request: Api; writable: boolean }) {
  const cache = useQueryClient()
  const query = useQuery({
    queryKey: ['subtitle-provider'],
    queryFn: ({ signal }) => request<Config>(path, undefined, signal),
    staleTime: 0,
  })
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const config = query.data
  if (query.isError) return <p role="alert">{query.error.message}</p>
  if (!config?.service) return null
  const { name, url } = config.service
  async function save(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const form = new FormData(e.currentTarget)
    setBusy(true)
    setError('')
    setNotice('')
    try {
      const change = { enabled: form.has('enabled'), members: form.has('members') }
      cache.setQueryData(['subtitle-provider'], await request(path, change, undefined, 'PUT'))
      void cache.invalidateQueries({ queryKey: ['subtitle-options'] })
      setNotice('Saved.')
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <form
      key={String([config.enabled, config.members])}
      onSubmit={(e) => void save(e)}
      aria-label="Find subtitles"
    >
      <h2>Find subtitles</h2>
      <p>
        Search{' '}
        <a href={url} target="_blank" rel="noreferrer">
          {name}
        </a>{' '}
        from a title’s details or the player. A search sends the title or its IDs, the languages and
        a fingerprint of the file. To add a subtitle, each person signs in with their own free
        account there and uses its daily downloads. Only they see what they add.
      </p>
      <fieldset disabled={busy || !writable}>
        <label className="hls-enabled">
          <input name="enabled" type="checkbox" defaultChecked={config.enabled} />
          Find subtitles on {name}
        </label>
        <label className="hls-enabled">
          <input name="members" type="checkbox" defaultChecked={config.members} />
          For everyone, not only administrators
        </label>
      </fieldset>
      {writable && (
        <div>
          <button disabled={busy}>Save</button>
        </div>
      )}
      {notice && <p role="status">{notice}</p>}
      {error && <p role="alert">{error}</p>}
    </form>
  )
}
