import { useState } from 'react'
import type { Api } from './api'

type Entry = { id: string; title: string; source: string }
type Plan = { token: string; library: string; source: string; trash: string }

export default function DownloadCleanup({
  request,
  refresh,
}: {
  request: Api
  refresh: () => void
}) {
  const [rows, setRows] = useState<Entry[]>()
  const [plan, setPlan] = useState<Plan & { id: string }>()
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const [moved, setMoved] = useState<Pick<Plan, 'source' | 'trash'>>()
  async function check(id?: string, token?: string) {
    setBusy(token ? 'Moving file…' : id ? 'Comparing files…' : 'Checking transfers…')
    setError('')
    setPlan(undefined)
    setMoved(undefined)
    const url = 'files/cleanup-completed'
    try {
      if (!id) {
        setRows((await request<{ entries: Entry[] }>(url, {})).entries)
      } else if (!token) {
        setPlan({ ...(await request<Plan>(url, { id })), id })
      } else {
        setMoved(await request<Pick<Plan, 'source' | 'trash'>>(url, { id, token }))
        setRows(rows?.filter((row) => row.id !== id))
        refresh()
      }
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy('')
    }
  }
  return (
    <fieldset disabled={!!busy}>
      <div className="import-heading">
        <strong>Completed downloads</strong>
        <button style={{ width: 'auto' }} onClick={() => void check()}>
          Review files
        </button>
      </div>
      <small>
        Compare recent single-file Usenet downloads with their library copies. Moving an original to
        trash keeps it on disk.
      </small>
      {busy && <small role="status">{busy}</small>}
      {error && <small role="alert">{error}</small>}
      {moved && (
        <div className="import-plan">
          <span role="status">Moved to trash. To restore, rename this hidden file</span>
          <code>{moved.trash}</code>
          <span>back to its original path</span>
          <code>{moved.source}</code>
        </div>
      )}
      {rows?.length === 0 && <small>No recent downloads to review.</small>}
      {rows?.map((row) => (
        <div className="import-match" key={row.id}>
          <div>
            <span>{row.title}</span>
            {plan?.id !== row.id && <button onClick={() => void check(row.id)}>Compare</button>}
          </div>
          <code>{row.source}</code>
          {plan?.id === row.id && (
            <div className="import-plan">
              <span>Keep this identical library copy</span>
              <code>{plan.library}</code>
              <span>Move the download to this hidden file</span>
              <code>{plan.trash}</code>
              <div className="import-actions">
                <button onClick={() => setPlan(undefined)}>Cancel</button>
                <button onClick={() => void check(row.id, plan.token)}>Move to trash</button>
              </div>
            </div>
          )}
        </div>
      ))}
    </fieldset>
  )
}
