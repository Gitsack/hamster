import { useEffect, useId, useRef, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import {
  ArrowDownToLine,
  Check,
  ChevronDown,
  List,
  RefreshCw,
  Scale,
  SlidersHorizontal,
  WandSparkles,
} from 'lucide-react'
import type { Api } from './api'
import type { Target } from './types'
import { ApiError } from './apiError'
import {
  formatSize,
  knownSize,
  releaseTail,
  tradeOffs,
  whyItWins,
  type Proposal,
} from './releases'
import { focusResult } from './focusResult'
import { ReleaseMetrics, ReleaseQuality, ReleaseTitle } from './ReleaseFacts'

export type Season = {
  seasonNumber: number
  episodes: { hasFile: boolean; requested: boolean; downloading: boolean }[]
}
export type Preference = { profile: string; client: string }
type Option = { name: string; id: string; enabled?: boolean; mediaType?: string; type?: string }

export function BestMatch({
  request,
  path,
  query,
  section,
  seasons,
  active,
  ready,
  sending,
  setSending,
  hasFile: listed,
  preference,
  setPreference,
  episodeName,
  episodeCode,
  onQueued,
  onCompare,
}: {
  request: Api
  path: string
  /** Set when the person changed the search in the other tab. */
  query?: string
  section: Target['section']
  seasons?: Season[]
  /** The tab is in front. It searches the first time that happens. */
  active: boolean
  ready: boolean
  sending: boolean
  setSending: (sending: boolean) => void
  hasFile?: boolean
  preference: Preference
  setPreference: (preference: Preference) => void
  episodeName: (id: string) => string | undefined
  /** Of the given episode, or else of the chosen one. */
  episodeCode: (id?: string | null) => string | undefined
  onQueued: (title: string) => void
  onCompare: () => void
}) {
  const [options, setOptions] = useState(false)
  const nameId = useId()
  const sendsId = useId()
  // Set when the server knows of a file that the caller did not mention.
  const [owned, setOwned] = useState(false)
  const hasFile = owned || listed
  // The server previews a single episode, even for a whole show or season.
  const existing = seasons?.filter((s) => s.episodes.some((e) => e.hasFile && !e.downloading))
  const missing = seasons?.some((s) =>
    s.episodes.some((e) => e.requested && !e.hasFile && !e.downloading)
  )
  const choices: { endpoint: string; label: string }[] = []
  if (missing === undefined ? hasFile !== true : missing) {
    choices.push({
      endpoint: '/search',
      label: section === 'tvshows' ? 'First missing request' : 'Missing item',
    })
  }
  if (existing ? existing.length > 0 : hasFile !== false) {
    choices.push({
      endpoint: '/redownload',
      label: existing ? 'New copy · Any season' : 'New copy',
    })
    if (existing && existing.length > 1)
      for (const { seasonNumber } of existing) {
        choices.push({
          endpoint: '/season/' + seasonNumber + '/redownload',
          label: 'New copy · ' + (seasonNumber ? 'Season ' + seasonNumber : 'Specials'),
        })
      }
  }
  const [choice, setChoice] = useState('')
  const endpoint = choices.find((c) => c.endpoint === choice)?.endpoint ?? choices[0]?.endpoint
  const newCopy = endpoint !== '/search'
  const [answer, setAnswer] = useState<Proposal & { endpoint: string }>()
  const [error, setError] = useState<Error>()
  const [queued, setQueued] = useState('')
  const [pending, setPending] = useState(false)
  const running = useRef<AbortController>(undefined)
  const started = useRef(false)
  // Set at once, so a second press before the next render sends nothing.
  const confirmed = useRef(false)
  const added = useRef<HTMLParagraphElement>(null)
  const failed = useRef<HTMLDivElement>(null)
  const again = useRef<HTMLButtonElement>(null)
  function useOptions(key: string) {
    return useQuery({
      queryKey: ['admin', key],
      enabled: options,
      queryFn: ({ signal }) => request<Option[]>(key, undefined, signal),
    })
  }
  const profiles = useOptions('qualityprofiles')
  const clients = useOptions('downloadclients')
  const media = section === 'tvshows' ? 'tv' : section === 'albums' ? 'music' : section
  function reset() {
    running.current?.abort()
    setPending(false)
    setAnswer(undefined)
    setError(undefined)
    setQueued('')
  }
  function prefer(part: Partial<Preference>) {
    reset()
    setPreference({ ...preference, ...part })
  }
  async function find() {
    if (!endpoint || sending) return
    reset()
    const ctrl = new AbortController()
    running.current = ctrl
    setPending(true)
    try {
      const ask = (endpoint: string) =>
        request<Proposal>(
          path + endpoint,
          {
            qualityProfileId: preference.profile || undefined,
            downloadClientId: preference.client || undefined,
            q: query,
          },
          ctrl.signal
        )
      let used = endpoint
      const data = await ask(endpoint).catch(async (e) => {
        // Refused because the item has a file or is in the queue. A new copy settles which:
        // it also refuses queued items. Both calls only preview.
        const conflict = e instanceof ApiError && e.status === 409
        if (!conflict || seasons || endpoint !== '/search') throw e
        const copy = await ask('/redownload').catch(() => {
          throw e
        })
        used = '/redownload'
        if (!ctrl.signal.aborted) setOwned(true)
        return copy
      })
      if (!ctrl.signal.aborted) setAnswer({ ...data, endpoint: path + used })
    } catch (e) {
      if (ctrl.signal.aborted) return
      setError(e instanceof Error ? e : new Error('Unable to check this item.'))
      // The title has no usable profile, so put the choice in front.
      if (e instanceof ApiError && e.status === 400) setOptions(true)
    } finally {
      if (!ctrl.signal.aborted) setPending(false)
    }
  }
  async function confirm() {
    if (!answer || sending || confirmed.current) return
    confirmed.current = true
    setSending(true)
    setError(undefined)
    try {
      await request(answer.endpoint, { confirmToken: answer.confirmToken })
      setQueued(answer.release.title)
      onQueued(answer.release.title)
    } catch (e) {
      setError(e instanceof Error ? e : new Error('Check the download client before retrying.'))
    } finally {
      // The confirmation works once, whatever happened.
      setAnswer(undefined)
      setSending(false)
      confirmed.current = false
    }
  }
  useEffect(() => {
    if (!active || !ready || !endpoint || started.current) return
    started.current = true
    void find()
  })
  useEffect(
    () => () => {
      started.current = false
      running.current?.abort()
    },
    []
  )
  useEffect(() => {
    if (queued) focusResult(added.current)
  }, [queued])
  useEffect(() => {
    if (error) focusResult(failed.current)
  }, [error])
  useEffect(() => {
    if (pending) focusResult(again.current)
  }, [pending])
  const compare = (
    <button disabled={sending} onClick={onCompare}>
      <List />
      Compare all releases
    </button>
  )
  const episode = seasons && answer?.episodeId ? episodeName(answer.episodeId) : undefined
  return (
    <section className="best-match" aria-label="Best match" hidden={!active}>
      {!endpoint ? (
        ready && (
          <div className="best-none">
            <p>
              {seasons?.some((s) => s.episodes.length)
                ? 'Choose an episode or request a missing episode first.'
                : 'Add episodes to the show to preview a match.'}
            </p>
            {compare}
          </div>
        )
      ) : (
        <>
          <div className="best-bar">
            {choices.length > 1 && (
              <select
                aria-label="Look for"
                value={endpoint}
                disabled={sending}
                onChange={(e) => {
                  reset()
                  setChoice(e.target.value)
                }}
              >
                {choices.map((c) => (
                  <option key={c.endpoint} value={c.endpoint}>
                    {c.label}
                  </option>
                ))}
              </select>
            )}
            <button
              className="match-settings"
              aria-expanded={options}
              disabled={sending}
              onClick={() => setOptions(!options)}
            >
              <SlidersHorizontal />
              Profile &amp; client
              <ChevronDown />
            </button>
            {/* Stays while it checks, so the keyboard keeps its place. */}
            {(answer || pending) && (
              <button
                className="best-again"
                ref={again}
                disabled={sending}
                aria-disabled={pending}
                onClick={() => !pending && find()}
              >
                <RefreshCw />
                Check again
              </button>
            )}
          </div>
          {options && (
            <div className="best-options">
              <label>
                Quality profile
                <select
                  value={preference.profile}
                  disabled={sending}
                  onChange={(e) => prefer({ profile: e.target.value })}
                >
                  <option value="">Assigned profile</option>
                  {profiles.data
                    ?.filter((p) => !p.mediaType || p.mediaType === media)
                    .map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}
                      </option>
                    ))}
                </select>
              </label>
              <label>
                Download client
                <select
                  value={preference.client}
                  disabled={sending}
                  onChange={(e) => prefer({ client: e.target.value })}
                >
                  <option value="">Automatic</option>
                  {clients.data
                    ?.filter((c) => c.enabled && c.type !== 'rtorrent')
                    .map((c) => (
                      <option key={c.id} value={c.id}>
                        {c.name}
                      </option>
                    ))}
                </select>
              </label>
              {(profiles.error || clients.error) && <p role="alert">Could not load preferences.</p>}
            </div>
          )}
          {!answer && !pending && !error && !queued && ready && (
            <button className="primary" disabled={sending} onClick={find}>
              <WandSparkles />
              Preview {newCopy ? 'new copy' : 'best match'}
            </button>
          )}
        </>
      )}
      {(pending || (!ready && !answer)) && (
        <p role="status">Checking releases for the best match…</p>
      )}
      {error && (
        // The alert announces the message, so the group that takes the focus has its own short name.
        <div className="best-none" role="group" aria-label="Error" ref={failed} tabIndex={-1}>
          <p role="alert">{error.message}</p>
          <div className="best-retry">
            <button disabled={sending} onClick={find}>
              <RefreshCw />
              Check again
            </button>
            {compare}
          </div>
        </div>
      )}
      {queued && (
        <p role="status" className="best-queued" ref={added} tabIndex={-1}>
          <Check />
          <span>
            <strong>Added to queue.</strong> Follow progress in Activity.
          </span>
        </p>
      )}
      {answer && !answer.found && <NoMatch answer={answer} compare={compare} />}
      {answer?.found && (
        <div className="best-proposal">
          <p className="sr" role="status">
            Best match found
          </p>
          <p className="best-eyebrow">
            {[
              newCopy ? 'New copy' : 'Best match',
              episode,
              answer.considered && answer.considered > 1
                ? 'chosen from ' + answer.considered + ' releases'
                : '',
            ]
              .filter(Boolean)
              .join(' · ')}
          </p>
          <ReleaseTitle id={nameId} title={answer.release.title} />
          <p className="release-quality">
            <b>{answer.release.score} pts</b>
            <ReleaseQuality release={answer.release} />
            <span>{answer.release.indexer}</span>
          </p>
          <ReleaseMetrics
            release={answer.release}
            seeders={answer.release.protocol === 'torrent'}
          />
          <div className="best-reasons">
            <Reasons title="Why it wins" list={whyItWins(answer)} good />
            <Reasons title="Worth knowing" list={tradeOffs(answer)} />
          </div>
          {answer.runnerUp && (
            <p className="best-runner">
              <Scale />
              <span>
                Next best: {answer.runnerUp.title}{' '}
                <span>
                  {[
                    answer.runnerUp.score + ' pts',
                    formatSize(knownSize(answer.runnerUp)),
                    answer.runnerUp.grabs != null &&
                      answer.runnerUp.grabs.toLocaleString() + ' grabs',
                  ]
                    .filter(Boolean)
                    .join(' · ')}
                </span>
              </span>
            </p>
          )}
          {newCopy && (
            <p>The new copy waits for manual import. Your existing file stays in place.</p>
          )}
          <div className="best-actions">
            <button
              className="primary"
              aria-describedby={nameId + ' ' + sendsId}
              disabled={sending}
              onClick={confirm}
            >
              <ArrowDownToLine />
              {sending ? 'Sending…' : 'Confirm download'}
            </button>
            {compare}
            {/* On a phone the name and the episode have scrolled away by now. The button is
                described by the full name, so its end is only for the eye. */}
            <span id={sendsId}>
              Sends{' '}
              <strong>
                {[episodeCode(answer.episodeId), answer.release.quality?.name]
                  .filter(Boolean)
                  .map((part) => part + ' · ')}
                <span aria-hidden="true">{releaseTail(answer.release.title)}</span>
              </strong>{' '}
              to <strong>{answer.client.name}</strong>
            </span>
          </div>
        </div>
      )}
    </section>
  )
}

function Reasons({ title, list, good }: { title: string; list: string[]; good?: boolean }) {
  if (!list.length) return null
  return (
    <div data-good={good}>
      <h4>{title}</h4>
      <ul>
        {list.map((text) => (
          <li key={text}>{text}</li>
        ))}
      </ul>
    </div>
  )
}

/** Says which of the very different reasons for an empty tab applies. */
function NoMatch({ answer, compare }: { answer: Proposal; compare: React.ReactNode }) {
  const { sources, considered = 0, skippedIndexers = [], reasons = [], closest = [] } = answer
  const silent = skippedIndexers.length > 0 && sources === skippedIndexers.length
  const title =
    sources === 0
      ? 'No active search indexers'
      : silent
        ? 'No indexer answered'
        : considered
          ? 'No release qualifies'
          : 'No releases found'
  return (
    <div className="best-none">
      <div role="status">
        <h3>{title}</h3>
      </div>
      {sources === 0 ? (
        <p>
          Enable one in <a href="#/tools/indexers">Settings</a>.
        </p>
      ) : silent ? (
        <p>{skippedIndexers.join(', ')} did not answer. Check again in a moment.</p>
      ) : considered ? (
        <p>
          {considered === 1 ? 'One release was found' : considered + ' releases were found'}, but
          none can be downloaded with {answer.profile || 'this quality profile'}.
        </p>
      ) : (
        <p>The indexers offer nothing under this title. Edit the search under All releases.</p>
      )}
      {!silent && skippedIndexers.length > 0 && (
        <p>{skippedIndexers.join(', ')} did not answer, so a match may still exist.</p>
      )}
      {considered > closest.length && reasons.length > 0 && (
        <ul className="best-tally">
          {reasons.map(({ reason, count }) => (
            <li key={reason}>
              <b>{count}</b> {reason}
            </li>
          ))}
        </ul>
      )}
      {closest.length > 0 && (
        <div className="best-closest">
          <h4>Closest alternatives</h4>
          {closest.map((r, i) => (
            <div key={i}>
              <ReleaseTitle title={r.title} />
              <p className="release-meta">
                <ReleaseQuality release={r} />
                {[
                  formatSize(knownSize(r)),
                  r.grabs != null && r.grabs.toLocaleString() + ' grabs',
                  r.indexer,
                ].map((fact) => fact && <span key={fact}>{fact}</span>)}
              </p>
              <p className="release-reason">
                {(r.rejections?.length ? r.rejections : [r.reason]).join(' · ')}
              </p>
            </div>
          ))}
        </div>
      )}
      {compare}
    </div>
  )
}
