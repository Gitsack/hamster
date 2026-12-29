import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { BookOpen, Disc3, Film, Tv, RefreshCw, Search, ArrowRight } from 'lucide-react'
import type { Context } from './Tools'
import { formatDate } from './formatDate'
import Recovery from './Recovery'
import PausedRetries from './PausedRetries'
import './automation.css'

const libraries = [
  ['movies', 'Movies', Film],
  ['tvshows', 'TV shows', Tv],
  ['albums', 'Music', Disc3],
  ['books', 'Books', BookOpen],
] as const
const labels = {
  checking: 'Checking',
  suggested: 'Suggested',
  queued: 'Sent to client',
  skipped: 'Skipped',
  sending: 'Sending',
  hold: 'Check client',
}
type Mode = 'manual' | 'assisted' | 'automatic'
type Rule = { mode: Mode; upgrades: boolean }
type Rules = Record<string, Rule>
type Explanation = {
  skipped?: Record<string, number>
  skippedIndexers?: string[]
  message?: string
  profile?: string
  upgrade?: boolean
  title: string
}
type Decision = Explanation & {
  phase: keyof typeof labels
  itemId: string
  parentId: string
  section: string
  checkedAt: string
  score?: number
  quality?: string
  client?: string
  release?: string
}
type Status = { rules: Rules; revision: string; paused: boolean; attempts: Decision[] }
type Preview = Explanation & {
  confirmToken?: string
  client?: { name: string }
  release?: { title: string; quality: { name: string }; score: number; indexer: string }
}
const manual: Rule = { mode: 'manual', upgrades: false }

function Why({ item }: { item: Explanation }) {
  return (
    <>
      {item.message && <p>{item.message}</p>}
      {item.skipped && (
        <p>
          {Object.entries(item.skipped)
            .map(([reason, n]) => n + ' × ' + reason)
            .join(' · ')}
        </p>
      )}
      {!!item.skippedIndexers?.length && (
        <p>Unavailable sources · {item.skippedIndexers.join(', ')}</p>
      )}
    </>
  )
}

export default function Automation({ context }: { context: Context }) {
  const { request, user, writable, enabled, jobs } = context
  const cache = useQueryClient()
  const query = useQuery({
    queryKey: ['automation', user.id],
    queryFn: ({ signal }) => request<Status>('automation', undefined, signal),
    refetchInterval: 30000,
  })
  const [draft, setDraft] = useState<Pick<Status, 'rules' | 'revision'>>()
  const [preview, setPreview] = useState<Preview>()
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [busy, setBusy] = useState(false)
  const [filter, setFilter] = useState('')
  const data = query.data
  if (!data)
    return query.isError ? (
      <p role="alert">
        {query.error.message}
        <button onClick={() => void query.refetch()}>Retry</button>
      </p>
    ) : (
      <p>Loading…</p>
    )
  const rules = draft?.rules ?? data.rules
  const active = Object.values(data.rules).some((r) => r.mode !== 'manual')
  const live = jobs && !data.paused && active
  const attempts = data.attempts.filter((row) => !filter || row.phase === filter)
  function edit(key: string, rule: Rule) {
    setDraft({ revision: draft?.revision ?? data!.revision, rules: { ...rules, [key]: rule } })
    setNotice('')
    setError('')
    setPreview(undefined)
  }
  async function run(work: () => Promise<void>) {
    if (busy || !writable) return
    setBusy(true)
    setError('')
    setNotice('')
    setPreview(undefined)
    try {
      await work()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Check the server connection.')
    } finally {
      await query.refetch()
      setBusy(false)
    }
  }
  function save() {
    if (!draft) return
    const entries = libraries.filter(([id]) => rules[id]?.mode === 'automatic')
    if (
      entries.length &&
      !confirm(
        'Allow automatic downloads for ' +
          entries.map(([, label]) => label).join(', ') +
          '? Existing requests and enabled upgrades are included when background jobs run.'
      )
    )
      return
    void run(async () => {
      await request(
        'automation',
        {
          revision: draft.revision,
          rules: Object.fromEntries(libraries.map(([key]) => [key, rules[key] ?? manual])),
          confirmAutomatic: !!entries.length,
        },
        undefined,
        'PUT'
      )
      setDraft(undefined)
      setNotice('Automation settings saved.')
    })
  }
  function inspect(itemId?: string) {
    void run(async () => {
      const proposal = await request<Preview>('automation/preview', { itemId })
      setPreview(proposal)
      requestAnimationFrame(() =>
        document.querySelector('.automation-preview')?.scrollIntoView({ block: 'nearest' })
      )
    })
  }
  function send(confirmToken: string) {
    void run(async () => {
      await request('automation/confirm', { confirmToken })
      setNotice('Release sent. Follow its progress in Activity.')
      for (const key of ['activity', 'activityCounts', 'dashboard-queue'])
        void cache.invalidateQueries({ queryKey: [key, user.id] })
    })
  }
  function reset(row: Decision) {
    if (
      !confirm(
        'Resume checks for ' + row.title + '? Verify the client has no copy of this transfer first.'
      )
    )
      return
    void run(async () => {
      await request('automation/reset', { itemId: row.itemId })
      setNotice('Checks can resume for ' + row.title + '.')
    })
  }
  return (
    <div className="automation">
      <div className="automation-heading">
        <h2>Download automation</h2>
        <a href="#/tools/system/tasks" data-live={live}>
          {!jobs
            ? 'Jobs off'
            : data.paused
              ? 'Monitor paused'
              : active
                ? 'Checking every minute'
                : 'Manual'}
          <ArrowRight />
        </a>
      </div>
      <p>
        Assisted finds releases for review. Automatic also sends eligible matches to your clients.
        Manual leaves searches to you.
      </p>
      <div className="automation-rules">
        {libraries.map(([id, label, Icon]) => {
          const rule = rules[id] ?? manual
          const video = id === 'movies' || id === 'tvshows'
          const on = enabled.includes(id)
          return (
            <div className="automation-rule" key={id}>
              <div>
                <Icon />
                <strong>{label}</strong>
                {!on && <small>Library off</small>}
              </div>
              {video && rule.mode !== 'manual' && (
                <label>
                  <input
                    disabled={!writable || busy}
                    type="checkbox"
                    checked={rule.upgrades}
                    onChange={(e) => edit(id, { ...rule, upgrades: e.target.checked })}
                    aria-label={'Check upgrades for ' + label}
                  />{' '}
                  Check upgrades
                </label>
              )}
              <select
                aria-label={label + ' automation'}
                disabled={!writable || busy}
                value={rule.mode}
                onChange={(e) =>
                  edit(id, {
                    mode: e.target.value as Mode,
                    upgrades: rule.upgrades && e.target.value !== 'manual',
                  })
                }
              >
                <option value="manual">Manual</option>
                <option value="assisted">Assisted</option>
                <option value="automatic">Automatic</option>
              </select>
            </div>
          )
        })}
      </div>
      {draft && (
        <div className="automation-save">
          <button disabled={busy} onClick={() => setDraft(undefined)}>
            Discard
          </button>
          <button className="primary" disabled={busy || !writable} onClick={save}>
            Save rules
          </button>
        </div>
      )}
      {Object.values(rules).some((rule) => rule.upgrades) && (
        <p>
          Upgrades check followed video titles below their profile cutoff. Existing files stay in
          place. Review new copies in Imports.
        </p>
      )}
      <details>
        <summary>Which releases qualify?</summary>
        <p>
          One shared library request with an assigned <a href="#/tools/quality">quality profile</a>{' '}
          is checked per cycle. Eligible results must match the catalog title and year, episode or
          creator, include size and quality, and pass profile rules. The highest score wins.
        </p>
        <p>
          Misses wait 30 minutes. Suggestions wait six hours. Upgrades wait a day. Failed releases
          are skipped for 30 days and three failures in 24 hours stop new attempts for that title
          until the count drops.
        </p>
        <p>
          Storage errors in the download client, such as a full or missing disk, do not count
          against a release. The same one is tried again after 30 minutes, then after one, two, four
          and at most six hours.
        </p>
        <p>
          A paused download waits until you resume it, even if it fails in the meantime. Only
          qBittorrent shows when someone pauses a torrent that has already failed. In every other
          case, choose Pause retries on the failed download in{' '}
          <a href="#/tools/activity/failed">Activity</a>. It stops one title and nothing else.
        </p>
        <p>
          Pausing the <a href="#/tools/system/tasks">download monitor</a> pauses scheduled searches.
          Manually previewing checks one item without sending it.
        </p>
      </details>
      <PausedRetries context={context} />
      <Recovery context={context} />
      <div className="automation-heading">
        <h2>Recent checks</h2>
        <button
          className="icon"
          title="Refresh checks"
          aria-label="Refresh checks"
          disabled={query.isFetching}
          onClick={() => void query.refetch()}
        >
          <RefreshCw />
        </button>
        {writable && active && (
          <button disabled={busy || !!draft} onClick={() => inspect()}>
            <Search /> Preview next
          </button>
        )}
      </div>
      {busy && <p role="status">Working…</p>}
      {notice && <p role="status">{notice}</p>}
      {(error || query.error) && <p role="alert">{error || query.error?.message}</p>}
      {preview && (
        <section className="automation-preview" aria-live="polite">
          <strong>{preview.title ?? 'Preview'}</strong>
          {preview.release && (
            <>
              <p>{preview.release.title}</p>
              <p>
                {preview.release.quality.name} · {preview.release.score} pts · {preview.profile} ·{' '}
                {preview.release.indexer} → {preview.client?.name}
              </p>
            </>
          )}
          <Why item={preview} />
          <div className="automation-save">
            <button onClick={() => setPreview(undefined)}>Close</button>
            {preview.confirmToken && writable && (
              <button
                className="primary"
                disabled={busy}
                onClick={() => send(preview.confirmToken!)}
              >
                Confirm download
              </button>
            )}
          </div>
        </section>
      )}
      {!!data.attempts.length && (
        <select
          aria-label="Filter decisions"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
        >
          <option value="">All decisions</option>
          {Object.entries(labels).map(([id, label]) => (
            <option key={id} value={id}>
              {label}
            </option>
          ))}
        </select>
      )}
      {!attempts.length && (
        <p>
          {filter
            ? 'No matching checks.'
            : active
              ? 'Waiting for an eligible request.'
              : 'Choose Assisted to preview recommendations without automatic downloads.'}
        </p>
      )}
      {attempts.map((row) => (
        <section className="automation-decision" key={row.itemId} data-state={row.phase}>
          <div>
            <a href={'#/' + row.section + '/' + row.parentId}>{row.title}</a>
            <p>
              <strong>{labels[row.phase]}</strong> · {row.upgrade ? 'Upgrade' : 'Request'} ·{' '}
              {formatDate(row.checkedAt, 'long')}
            </p>
            {row.release && (
              <>
                <p>{row.release}</p>
                <p>
                  {row.quality} · {row.score} pts · {row.profile} → {row.client}
                </p>
              </>
            )}
            <Why item={row} />
          </div>
          {row.phase === 'queued' ? (
            <a href="#/tools/activity">Activity</a>
          ) : (
            writable &&
            (row.phase === 'hold' || row.phase === 'sending' ? (
              <button
                disabled={
                  busy ||
                  (row.phase === 'sending' && Date.now() - Date.parse(row.checkedAt) < 900000)
                }
                onClick={() => reset(row)}
              >
                Clear hold
              </button>
            ) : (
              data.rules[row.section]?.mode !== 'manual' &&
              row.phase !== 'checking' && (
                <button disabled={busy || !!draft} onClick={() => inspect(row.itemId)}>
                  Preview
                </button>
              )
            ))
          )}
        </section>
      ))}
    </div>
  )
}
