import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import type { Context } from './Tools'
import { duration } from './queue'

type Settings = {
  stallMinutes: number
  autoRetry: boolean
  maxAttempts: number
  delayMinutes: number
}

/** The presets, plus the saved value when it is not one of them. */
function options(presets: number[], value: number) {
  return presets.includes(value) ? presets : [...presets, value].sort((a, b) => a - b)
}
const length = (minutes: number) => duration(minutes * 60)

/** When a download counts as stalled and whether Hamster replaces it by itself. */
export default function Recovery({ context }: { context: Context }) {
  const { request, user, writable, jobs } = context
  const query = useQuery({
    queryKey: ['recovery', user.id],
    queryFn: ({ signal }) => request<Settings>('automation/recovery', undefined, signal),
  })
  const [draft, setDraft] = useState<Settings>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const value = draft ?? query.data
  if (!value)
    return query.isError ? (
      <p role="alert">
        {query.error.message} <button onClick={() => void query.refetch()}>Retry</button>
      </p>
    ) : null
  const off = !writable || busy
  function edit(change: Partial<Settings>) {
    setDraft({ ...value!, ...change })
    setError('')
    setNotice('')
  }
  async function save() {
    if (!draft) return
    setBusy(true)
    setError('')
    try {
      await request('automation/recovery', draft, undefined, 'PUT')
      await query.refetch()
      setDraft(undefined)
      setNotice('Settings for failed downloads saved.')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Check the server connection.')
    } finally {
      setBusy(false)
    }
  }
  return (
    <section className="automation-recovery">
      <h2>Failed and stalled downloads</h2>
      <div className="automation-rule">
        <label htmlFor="stall-after">Mark as stalled after no progress for</label>
        <select
          id="stall-after"
          disabled={off}
          value={value.stallMinutes}
          onChange={(e) => edit({ stallMinutes: Number(e.target.value) })}
        >
          {options([0, 30, 60, 120, 360, 720, 1440], value.stallMinutes).map((minutes) => (
            <option key={minutes} value={minutes}>
              {minutes ? length(minutes) : 'Never'}
            </option>
          ))}
        </select>
      </div>
      <div className="automation-rule">
        <label>
          <input
            type="checkbox"
            disabled={off}
            checked={value.autoRetry}
            onChange={(e) => edit({ autoRetry: e.target.checked })}
          />
          Block and try another release automatically
        </label>
      </div>
      {value.autoRetry && (
        <>
          <div className="automation-rule">
            <label htmlFor="retry-attempts">Attempts per title in 30 days</label>
            <select
              id="retry-attempts"
              disabled={off}
              value={value.maxAttempts}
              onChange={(e) => edit({ maxAttempts: Number(e.target.value) })}
            >
              {options([1, 2, 3, 5, 10], value.maxAttempts).map((n) => (
                <option key={n}>{n}</option>
              ))}
            </select>
          </div>
          <div className="automation-rule">
            <label htmlFor="retry-delay">Wait before each attempt</label>
            <select
              id="retry-delay"
              disabled={off}
              value={value.delayMinutes}
              onChange={(e) => edit({ delayMinutes: Number(e.target.value) })}
            >
              {options([5, 15, 30, 60, 180, 720, 1440], value.delayMinutes).map((minutes) => (
                <option key={minutes} value={minutes}>
                  {length(minutes)}
                </option>
              ))}
            </select>
          </div>
          <p>
            Applies to stalled downloads and to new failures of broken or incomplete releases. Full
            disks and connection problems wait for you. Each attempt appears in{' '}
            <a href="#/tools/activity/history">History</a>.
            {!jobs && ' Background jobs are off, so nothing is retried now.'}
          </p>
        </>
      )}
      {draft && (
        <div className="automation-save">
          <button disabled={busy} onClick={() => setDraft(undefined)}>
            Discard
          </button>
          <button className="primary" disabled={off} onClick={() => void save()}>
            Save
          </button>
        </div>
      )}
      {notice && <p role="status">{notice}</p>}
      {error && <p role="alert">{error}</p>}
    </section>
  )
}
