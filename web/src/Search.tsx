import { Fragment, useEffect, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Search as Lens,
  ArrowDownToLine,
  Check,
  SlidersHorizontal,
  ChevronDown,
  WandSparkles,
  Pencil,
  RefreshCw,
} from 'lucide-react'
import type { Api } from './api'
import type { Bitrate, Target } from './types'
import { ReleaseBitrate } from './ReleaseBitrate'
import { ReleaseNotes } from './ReleaseNotes'
import './search.css'

type Props = {
  request: Api
  writable: boolean
  initialQuery?: string
  initialEpisode?: { id: string; code: string }
  target?: Target
  hasFile?: boolean
  autoSearch?: boolean
}
type Release = {
  title: string
  token: string | null
  indexer: string
  size: number | null
  protocol: 'usenet' | 'torrent'
  score?: number
  quality?: {
    name: string | null
    codec: string | null
    audioCodec: string | null
    hdr: string | null
    languages: string[]
  }
  customFormats?: { name: string; score: number }[]
  accepted?: boolean
  rejections?: string[]
  notes?: string[]
  bitrate?: Bitrate
}
type Show = {
  seasons: {
    seasonNumber: number
    episodes: {
      id: string
      episodeNumber: number
      title: string | null
      hasFile: boolean
      episodeFileId?: string | null
      requested: boolean
      downloading: boolean
    }[]
  }[]
}
type Result = {
  profile?: string | null
  sources: number
  results: Release[]
  skippedIndexers: string[]
  clients: { id: string; name: string; protocol: string }[]
}

function size(bytes: number | null) {
  if (!bytes || bytes < 0) return '—'
  const unit = Math.min(4, Math.floor(Math.log(bytes) / Math.log(1024)))
  return (
    (bytes / 1024 ** unit).toLocaleString(undefined, { maximumFractionDigits: 1 }) +
    ' ' +
    ['B', 'KiB', 'MiB', 'GiB', 'TiB'][unit]
  )
}

function episodeQuery(base: string, code?: string) {
  return code ? base.slice(0, 255 - code.length) + ' ' + code : base.slice(0, 256)
}

export default function Search({
  request,
  writable,
  target,
  hasFile,
  initialEpisode,
  initialQuery = '',
  autoSearch = false,
}: Props) {
  const cache = useQueryClient()
  const linked = target && !['artists', 'authors'].includes(target.section)
  const [best, setBest] = useState(false)
  const [query, setQuery] = useState(() => episodeQuery(initialQuery, initialEpisode?.code))
  const [editing, setEditing] = useState(!linked || !initialQuery.trim())
  const [filtersOpen, setFiltersOpen] = useState(false)
  const [episode, setEpisode] = useState(initialEpisode?.id ?? '')
  const show = useQuery({
    queryKey: ['episode-editor', target?.id],
    enabled: target?.section === 'tvshows',
    queryFn: ({ signal }) => request<Show>('tvshows/' + target?.id, undefined, signal),
  })
  const groups =
    show.data?.seasons.map((season) => ({
      season: season.seasonNumber,
      episodes: season.episodes.map((e) => ({
        ...e,
        code:
          'S' +
          String(season.seasonNumber).padStart(2, '0') +
          'E' +
          String(e.episodeNumber).padStart(2, '0'),
      })),
    })) ?? []
  const episodes = groups.flatMap((group) => group.episodes)
  const selected = episodes.find((e) => e.id === episode)
  const selectedCode =
    selected?.code ?? (episode === initialEpisode?.id ? initialEpisode.code : undefined)
  const path = linked
    ? target.section + '/' + target.id + (episode ? '/episodes/' + episode : '')
    : ''
  // The target comes from the library, never from the editable search string.
  const [submitted, submit] = useState<{ query: string; refresh?: boolean } | null>(
    (linked || autoSearch) && query.trim() ? { query } : null
  )
  function reset() {
    submit(null)
    setResult(undefined)
    setChosen('')
    setError('')
    setBusy(false)
  }
  function chooseEpisode(id: string) {
    reset()
    setEpisode(id)
    const code = episodes.find((e) => e.id === id)?.code
    const base =
      selectedCode && query.endsWith(' ' + selectedCode)
        ? query.slice(0, -selectedCode.length - 1)
        : query
    const next = episodeQuery(base, code)
    setQuery(next)
    if (!best && next.trim()) submit({ query: next })
  }
  const [result, setResult] = useState<Result>()
  const [busy, setBusy] = useState(false)
  const [filter, setFilter] = useState('')
  const [provider, setProvider] = useState('')
  const [text, setText] = useState('')
  function clearFilters() {
    setChosen('')
    setText('')
    setProvider('')
    setFilter('')
    setSort('')
  }
  const [sort, setSort] = useState('')
  const [chosen, setChosen] = useState('')
  const [client, setClient] = useState('')
  const [sending, setSending] = useState(false)
  const [queued, setQueued] = useState<string[]>([])
  const [error, setError] = useState('')
  useEffect(() => {
    if (!submitted?.query.trim()) return
    const ctrl = new AbortController()
    setBusy(true)
    setError('')
    setChosen('')
    if (!submitted.refresh) {
      setResult(undefined)
      setFiltersOpen(false)
      clearFilters()
    }
    request<Result>(
      (path ? path + '/releases?includeClients=true&q=' : 'indexers/search?q=') +
        encodeURIComponent(submitted.query.trim()),
      undefined,
      ctrl.signal
    )
      .then((data) => {
        if (!ctrl.signal.aborted) {
          setResult(data)
          setQueued([])
        }
      })
      .catch((e) => {
        if (!ctrl.signal.aborted) {
          setResult(undefined)
          setError(e instanceof Error ? e.message : 'Search unavailable')
        }
      })
      .finally(() => {
        if (!ctrl.signal.aborted) setBusy(false)
      })
    return () => ctrl.abort()
  }, [submitted, path, request])
  function refreshQueue() {
    for (const key of ['activity', 'activityCounts', 'dashboard-queue'])
      void cache.invalidateQueries({ queryKey: [key] })
  }
  async function grab() {
    if (!chosen || !client || busy || sending || !writable) return
    setSending(true)
    setError('')
    try {
      const rejected = result?.results.find((r) => r.token === chosen)?.accepted === false
      await request(path ? path + '/download' : 'queue/grab', {
        token: chosen,
        downloadClientId: client,
        overrideProfile: path ? rejected : undefined,
      })
      refreshQueue()
      setQueued((items) => [...items, chosen])
      setChosen('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Check the download client before retrying.')
      setChosen('')
    } finally {
      setSending(false)
    }
  }
  const filterCount = [provider, text, filter, sort].filter(Boolean).length
  const providers = [...new Set(result?.results.map((r) => r.indexer))].sort()
  if (provider && !providers.includes(provider)) providers.push(provider)
  const refresh = submitted && (
    <button
      className="icon refresh-releases"
      aria-label="Refresh releases"
      title="Search again for new releases"
      disabled={busy || sending}
      onClick={() => submit({ query: submitted.query, refresh: true })}
    >
      <RefreshCw />
    </button>
  )
  const words = text.toLocaleLowerCase().trim().split(/\s+/)
  const releases =
    result?.results.filter(
      (r) =>
        (!filter || r.protocol === filter) &&
        (!provider || r.indexer === provider) &&
        words.every((word) => r.title.toLocaleLowerCase().includes(word))
    ) ?? []
  if (sort)
    releases.sort((a, b) => {
      if (sort === 'title') return a.title.localeCompare(b.title, undefined, { numeric: true })
      if (sort === 'provider') return a.indexer.localeCompare(b.indexer)
      if (a.size === null || b.size === null)
        return Number(a.size === null) - Number(b.size === null)
      return (a.size - b.size) * (sort === 'small' ? 1 : -1)
    })
  return (
    <section className="release-view">
      {linked && (
        <div className="release-tools">
          {writable && (
            <div role="group" aria-label="Search mode" className="release-modes">
              <button
                disabled={sending}
                aria-pressed={!best}
                onClick={() => {
                  if (best && !submitted && query.trim()) submit({ query })
                  setBest(false)
                }}
              >
                All releases
              </button>
              <button
                disabled={sending}
                aria-pressed={best}
                onClick={() => {
                  setChosen('')
                  setBest(true)
                }}
              >
                Best match
              </button>
            </div>
          )}
          {!best && (
            <button
              className="edit-query"
              title={editing ? 'Hide search' : 'Edit search'}
              aria-expanded={editing}
              disabled={sending}
              onClick={() => {
                if (editing && !submitted) {
                  const original = episodeQuery(initialQuery, selectedCode)
                  setQuery(original)
                  submit({ query: original })
                }
                setEditing(!editing)
              }}
            >
              <Pencil />
              {editing ? 'Hide search' : 'Edit search'}
            </button>
          )}
          {(episodes.length > 0 || selectedCode) && (
            <select
              className="release-episode"
              aria-label="Episode"
              value={episode}
              disabled={sending}
              onChange={(e) => chooseEpisode(e.target.value)}
            >
              <option value="">Entire show</option>
              {!selected && selectedCode && <option value={episode}>{selectedCode}</option>}
              {groups.map(({ season, episodes }) => (
                <optgroup key={season} label={season ? 'Season ' + season : 'Specials'}>
                  {episodes.map((e) => (
                    <option key={e.id} value={e.id}>
                      {e.code}
                      {e.title ? ' · ' + e.title : ''}
                    </option>
                  ))}
                </optgroup>
              ))}
            </select>
          )}
        </div>
      )}
      {show.error && <p role="alert">Couldn’t load the episode list.</p>}
      {best && writable && path && target && (
        <BestMatch
          key={path}
          path={path}
          request={request}
          section={target.section}
          disabled={sending || show.isLoading}
          setBusy={setSending}
          seasons={episode ? undefined : show.data?.seasons}
          hasFile={
            selected
              ? selected.hasFile || !!selected.episodeFileId
              : target.section === 'tvshows'
                ? undefined
                : hasFile
          }
          onQueued={() => {
            reset()
            refreshQueue()
          }}
        />
      )}
      <div hidden={best} className="release-browser">
        {editing && (
          <form
            onSubmit={(e) => {
              e.preventDefault()
              if (!sending && !busy) submit({ query })
            }}
          >
            <input
              aria-label="Release name"
              type="search"
              autoFocus={!!linked || !initialQuery}
              maxLength={256}
              placeholder="Title, artist or release name"
              value={query}
              disabled={sending}
              onChange={(e) => {
                reset()
                setQuery(e.target.value)
              }}
            />
            <button
              className="primary"
              disabled={!query.trim() || busy || sending}
              aria-label="Search"
            >
              <Lens />
              <span>Search</span>
            </button>
          </form>
        )}
        {busy && !result && <p role="status">Searching indexers…</p>}
        {error && (
          <p role="alert">
            {error} {!result && refresh}
          </p>
        )}
        {result && (
          <>
            {!result.sources ? (
              <p>
                No active search indexers. Enable one in <a href="#/tools/indexers">Settings</a>.{' '}
                {refresh}
              </p>
            ) : (
              <>
                {result.skippedIndexers.length > 0 && (
                  <p role="status">Unavailable · {result.skippedIndexers.join(', ')}</p>
                )}
                <div className="release-summary">
                  <div role="status">
                    {busy ? (
                      'Searching indexers…'
                    ) : (
                      <strong>
                        {releases.length} {releases.length === 1 ? 'release' : 'releases'}
                      </strong>
                    )}
                    {path && result.profile && <span> · {result.profile}</span>}
                  </div>
                  {(result.results.length > 1 || filterCount > 0) && (
                    <button
                      aria-expanded={filtersOpen}
                      onClick={() => setFiltersOpen(!filtersOpen)}
                    >
                      <SlidersHorizontal />
                      Filters{filterCount > 0 && ' · ' + filterCount}
                    </button>
                  )}
                  {refresh}
                </div>
                {filtersOpen && (
                  <div className="release-filters">
                    <input
                      type="search"
                      aria-label="Filter results"
                      value={text}
                      placeholder="Filter results"
                      disabled={sending}
                      onChange={(e) => {
                        setChosen('')
                        setText(e.target.value)
                      }}
                    />
                    {(providers.length > 1 || provider) && (
                      <select
                        aria-label="Filter by indexer"
                        value={provider}
                        disabled={sending}
                        onChange={(e) => {
                          setChosen('')
                          setProvider(e.target.value)
                        }}
                      >
                        <option value="">All indexers</option>
                        {providers.map((name) => (
                          <option key={name}>{name}</option>
                        ))}
                      </select>
                    )}
                    {(filter || new Set(result.results.map((r) => r.protocol)).size > 1) && (
                      <select
                        aria-label="Protocol"
                        disabled={sending}
                        value={filter}
                        onChange={(e) => {
                          setFilter(e.target.value)
                          setChosen('')
                        }}
                      >
                        <option value="">All protocols</option>
                        <option value="usenet">Usenet</option>
                        <option value="torrent">Torrent</option>
                      </select>
                    )}
                    <select
                      aria-label="Sort releases"
                      value={sort}
                      onChange={(e) => setSort(e.target.value)}
                    >
                      <option value="">{path ? 'Best matches' : 'Indexer order'}</option>
                      <option value="title">Title (A–Z)</option>
                      <option value="provider">Indexer</option>
                      <option value="small">Smallest first</option>
                      <option value="large">Largest first</option>
                    </select>
                    {filterCount > 0 && (
                      <button disabled={sending} onClick={clearFilters}>
                        Clear filters
                      </button>
                    )}
                  </div>
                )}
                {!releases.length && (
                  <p>
                    {result.results.length
                      ? 'No releases match these filters.'
                      : 'No releases found. Try a shorter title.'}
                  </p>
                )}
                {releases.map((r, i) => {
                  const clients = result.clients.filter((c) => c.protocol === r.protocol)
                  const token = r.token
                  return (
                    <div key={token ?? i} className="release-item">
                      <div>
                        <strong>
                          {r.title.split(/(?<=[._])/).map((part, i) => (
                            <Fragment key={i}>
                              {part}
                              <wbr />
                            </Fragment>
                          ))}
                        </strong>
                        <p className="release-meta">
                          <b>{r.protocol === 'usenet' ? 'Usenet' : 'Torrent'}</b>
                          <span>{r.indexer}</span>
                          <span>{size(r.size)}</span>
                          <ReleaseBitrate bitrate={r.bitrate} />
                        </p>
                        {r.quality && (
                          <div className="release-verdict">
                            <p className="release-quality">
                              <b data-rejected={r.accepted === false}>
                                {r.accepted ? 'Match' : 'Review'} · {r.score} pts
                              </b>
                              {[
                                r.quality.name || 'Unknown quality',
                                r.quality.codec,
                                r.quality.hdr,
                                r.quality.audioCodec,
                                ...r.quality.languages,
                              ]
                                .filter(Boolean)
                                .map((value, index) => (
                                  <span key={index}>{value}</span>
                                ))}
                            </p>
                            {Boolean(r.customFormats?.length) && (
                              <p>
                                {r.customFormats
                                  ?.map((f) => f.name + ' ' + (f.score > 0 ? '+' : '') + f.score)
                                  .join(' · ')}
                              </p>
                            )}
                            {r.rejections?.map((reason) => (
                              <p className="release-reason" key={reason}>
                                {reason}
                              </p>
                            ))}
                            <ReleaseNotes notes={r.notes} />
                          </div>
                        )}
                      </div>
                      {!writable ? null : !token ? (
                        <small>External link</small>
                      ) : queued.includes(token) ? (
                        <span role="status">
                          <Check />
                          Queued
                        </span>
                      ) : !clients.length ? (
                        <small>No matching client</small>
                      ) : chosen === token ? (
                        <div className="release-confirm">
                          {clients.length === 1 ? (
                            <span>{clients[0].name}</span>
                          ) : (
                            <select
                              disabled={sending}
                              aria-label="Download client"
                              value={client}
                              onChange={(e) => setClient(e.target.value)}
                            >
                              {clients.map((c) => (
                                <option key={c.id} value={c.id}>
                                  {c.name}
                                </option>
                              ))}
                            </select>
                          )}
                          <button disabled={sending} onClick={() => setChosen('')}>
                            Cancel
                          </button>
                          <button className="primary" disabled={sending} onClick={grab}>
                            {sending
                              ? 'Sending…'
                              : r.accepted === false
                                ? 'Queue anyway'
                                : 'Add to queue'}
                          </button>
                        </div>
                      ) : (
                        <button
                          className="release-download"
                          title="Download"
                          aria-label={'Download ' + r.title}
                          disabled={busy || sending}
                          onClick={() => {
                            setChosen(token)
                            setClient(clients[0].id)
                            setError('')
                          }}
                        >
                          <ArrowDownToLine />
                          <span>Download</span>
                        </button>
                      )}
                    </div>
                  )
                })}
              </>
            )}
          </>
        )}
      </div>
    </section>
  )
}

type Proposal = {
  found: boolean
  message?: string
  confirmToken: string
  profile: string
  client: { name: string }
  release: Release
  /** The preference that put it ahead of the next best release. */
  decision?: string
  skippedIndexers: string[]
}
type Option = { name: string; id: string; enabled?: boolean; mediaType?: string; type?: string }
function BestMatch({
  request,
  path,
  section,
  seasons,
  disabled,
  setBusy,
  hasFile,
  onQueued,
}: {
  request: Api
  path: string
  section: Target['section']
  seasons?: Show['seasons']
  disabled: boolean
  setBusy: (busy: boolean) => void
  hasFile?: boolean
  onQueued: () => void
}) {
  const [client, setClient] = useState('')
  const [profile, setProfile] = useState('')
  const [options, setOptions] = useState(false)
  // The server previews a single episode, even for a whole show or season.
  const existing = seasons?.filter((s) => s.episodes.some((e) => e.hasFile && !e.downloading))
  const missing = seasons?.some((s) =>
    s.episodes.some((e) => e.requested && !e.hasFile && !e.downloading)
  )
  const choices = []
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
  const [proposal, setProposal] = useState<Proposal & { endpoint: string }>()
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [pending, setPending] = useState(false)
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
    setProposal(undefined)
    setError('')
    setNotice('')
  }
  async function act(endpoint: string, confirmToken?: string) {
    if (disabled) return
    setPending(true)
    setBusy(true)
    reset()

    try {
      if (confirmToken) {
        await request(endpoint, { confirmToken })
        onQueued()
        setNotice('Added to queue. Follow progress in Activity.')
      } else {
        const data = await request<Proposal>(endpoint, {
          qualityProfileId: profile || undefined,
          downloadClientId: client || undefined,
        })
        if (data.found) setProposal({ ...data, endpoint })
        else setNotice(data.message || 'No eligible release.')
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Unable to check this item.')
    } finally {
      setPending(false)
      setBusy(false)
    }
  }
  return (
    <section className="best-match" aria-label="Best match">
      {!endpoint ? (
        <p>
          {seasons?.some((s) => s.episodes.length)
            ? 'Choose an episode or request a missing episode first.'
            : 'Add episodes to the show to preview a match.'}
        </p>
      ) : (
        <>
          {choices.length > 1 && (
            <select
              aria-label="Look for"
              value={endpoint}
              disabled={disabled}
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
          <p>
            {newCopy
              ? 'Preview one new copy for manual import. Your existing file stays in place.'
              : seasons
                ? 'Preview the first requested episode missing from your library.'
                : 'Preview a release using the library title and quality profile.'}
          </p>
          <button
            className="match-settings"
            aria-expanded={options}
            disabled={disabled}
            onClick={() => setOptions(!options)}
          >
            <SlidersHorizontal />
            Profile &amp; client
            <ChevronDown />
          </button>
          {options && (
            <div className="best-options">
              <label>
                Quality profile
                <select
                  value={profile}
                  disabled={disabled}
                  onChange={(e) => {
                    reset()
                    setProfile(e.target.value)
                  }}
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
                  value={client}
                  disabled={disabled}
                  onChange={(e) => {
                    reset()
                    setClient(e.target.value)
                  }}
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
          {!proposal && !pending && (
            <button className="primary" disabled={disabled} onClick={() => act(path + endpoint)}>
              <WandSparkles />
              Preview {newCopy ? 'new copy' : 'best match'}
            </button>
          )}
        </>
      )}
      {error && <p role="alert">{error}</p>}
      {pending && <p role="status">Checking…</p>}
      {notice && <p role="status">{notice}</p>}
      {proposal && (
        <div className="best-proposal" role="status">
          <strong>{proposal.release.title}</strong>
          <p className="release-quality">
            <b>{proposal.release.score} pts</b>
            <span>{proposal.profile}</span>
            <span>{proposal.release.quality?.name || 'Unknown quality'}</span>
            <span>{size(proposal.release.size)}</span>
            <ReleaseBitrate bitrate={proposal.release.bitrate} />
            <span>{proposal.release.indexer}</span>
          </p>
          {proposal.decision && (
            <p className="release-decision">
              <b>Why this one</b> {proposal.decision}
            </p>
          )}
          <ReleaseNotes notes={proposal.release.notes} />
          {proposal.skippedIndexers.length > 0 && (
            <p>Unavailable · {proposal.skippedIndexers.join(', ')}</p>
          )}
          <p>
            Send to <strong>{proposal.client.name}</strong>?
          </p>
          <div className="best-options">
            <button
              className="primary"
              disabled={disabled}
              onClick={() => act(proposal.endpoint, proposal.confirmToken)}
            >
              Confirm download
            </button>
            <button disabled={disabled} onClick={reset}>
              Cancel
            </button>
          </div>
        </div>
      )}
    </section>
  )
}
