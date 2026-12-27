import { Fragment, useEffect, useRef, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Search as Lens, ArrowDownToLine, Check } from 'lucide-react'
import type { Api } from './api'
import type { Target } from './types'
import './search.css'

type Props = { request: Api; writable: boolean; initialQuery?: string; target?: Target }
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
}
type Show = {
  seasons: {
    seasonNumber: number
    episodes: { id: string; episodeNumber: number; title: string | null }[]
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

export default function Search({ request, writable, target, initialQuery = '' }: Props) {
  const cache = useQueryClient()
  const bindable = target && !['artists', 'authors'].includes(target.section)
  const [link, setLink] = useState(Boolean(bindable))
  const [query, setQuery] = useState(initialQuery.slice(0, 256))
  const [episode, setEpisode] = useState('')
  const show = useQuery({
    queryKey: ['episode-editor', target?.id],
    enabled: target?.section === 'tvshows' && link,
    queryFn: ({ signal }) => request<Show>('tvshows/' + target?.id, undefined, signal),
  })
  const episodes =
    show.data?.seasons.flatMap((season) =>
      season.episodes.map((e) => ({
        id: e.id,
        title: e.title,
        code:
          'S' +
          String(season.seasonNumber).padStart(2, '0') +
          'E' +
          String(e.episodeNumber).padStart(2, '0'),
      }))
    ) ?? []
  const path =
    target && bindable && link
      ? target.section + '/' + target.id + (episode ? '/episodes/' + episode : '')
      : ''
  function reset() {
    setResult(undefined)
    setChosen('')
    setError('')
  }
  function chooseEpisode(id: string) {
    reset()
    setEpisode(id)
    const code = episodes.find((e) => e.id === id)?.code
    setQuery(
      code ? initialQuery.slice(0, 255 - code.length) + ' ' + code : initialQuery.slice(0, 256)
    )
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
  }
  const [sort, setSort] = useState('')
  const [chosen, setChosen] = useState('')
  const [client, setClient] = useState('')
  const [sending, setSending] = useState(false)
  const [queued, setQueued] = useState<string[]>([])
  const [error, setError] = useState('')
  const task = useRef<AbortController | null>(null)
  useEffect(() => () => task.current?.abort(), [])
  async function search() {
    if (!query.trim() || sending) return
    task.current?.abort()
    const ctrl = new AbortController()
    task.current = ctrl
    setBusy(true)
    setError('')
    setResult(undefined)
    setChosen('')
    setQueued([])
    clearFilters()
    try {
      const data = await request<Result>(
        (path ? path + '/releases?includeClients=true&q=' : 'indexers/search?q=') +
          encodeURIComponent(query.trim()),
        undefined,
        ctrl.signal
      )
      if (!ctrl.signal.aborted) setResult(data)
    } catch (e) {
      if (!ctrl.signal.aborted) setError(e instanceof Error ? e.message : 'Search unavailable')
    } finally {
      if (!ctrl.signal.aborted) setBusy(false)
    }
  }
  async function grab() {
    if (!chosen || !client || sending || !writable) return
    setSending(true)
    setError('')
    try {
      const rejected = result?.results.find((r) => r.token === chosen)?.accepted === false
      await request(path ? path + '/download' : 'queue/grab', {
        token: chosen,
        downloadClientId: client,
        overrideProfile: path ? rejected : undefined,
      })
      for (const key of ['activity', 'activityCounts', 'dashboard-queue'])
        void cache.invalidateQueries({ queryKey: [key] })
      setQueued((items) => [...items, chosen])
      setChosen('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Check the download client before retrying.')
      setChosen('')
    } finally {
      setSending(false)
    }
  }
  const providers = [...new Set(result?.results.map((r) => r.indexer))].sort()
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
      <form
        onSubmit={(e) => {
          e.preventDefault()
          void search()
        }}
      >
        <input
          aria-label="Release name"
          type="search"
          autoFocus
          maxLength={256}
          placeholder="Title, artist or release name"
          value={query}
          disabled={busy || sending}
          onChange={(e) => {
            reset()
            setQuery(e.target.value)
          }}
        />
        <button className="primary" disabled={!query.trim() || busy || sending}>
          <Lens />
          {busy ? 'Searching…' : 'Search'}
        </button>
      </form>
      {bindable && (
        <label className="release-link">
          <input
            type="checkbox"
            checked={link}
            disabled={busy || sending}
            onChange={(e) => {
              if (episode) chooseEpisode('')
              reset()
              setLink(e.target.checked)
            }}
          />{' '}
          {writable ? 'Link downloads to' : 'Score releases for'}{' '}
          {initialQuery || 'this library item'}
        </label>
      )}
      {link &&
        target?.section === 'tvshows' &&
        (show.error ? (
          <p role="alert">Episodes unavailable. You can still search the whole show.</p>
        ) : (
          episodes.length > 0 && (
            <select
              className="release-episode"
              aria-label="Episode"
              value={episode}
              disabled={busy || sending}
              onChange={(e) => chooseEpisode(e.target.value)}
            >
              <option value="">Entire show</option>
              {episodes.map((e) => (
                <option key={e.id} value={e.id}>
                  {e.code}
                  {e.title ? ' · ' + e.title : ''}
                </option>
              ))}
            </select>
          )
        ))}
      {writable && path && target && (
        <BestMatch
          key={path}
          path={path}
          request={request}
          section={target.section}
          disabled={busy || sending}
          setBusy={setSending}
          seasons={episode ? undefined : show.data?.seasons}
          clearResults={reset}
        />
      )}
      {!path && !result && !busy && !error && (
        <p>Search enabled indexers by title or release name.</p>
      )}
      {error && <p role="alert">{error}</p>}
      {result && (
        <>
          {!result.sources ? (
            <p>
              No active search indexers. Enable one in <a href="#/tools/indexers">Settings</a>.
            </p>
          ) : (
            <>
              {result.skippedIndexers.length > 0 && (
                <p role="status">Unavailable · {result.skippedIndexers.join(', ')}</p>
              )}
              {path && (
                <p className="release-profile">
                  Ranked by {result.profile || 'default quality preferences'}. Scores use the
                  release title and reported size.
                </p>
              )}
              {!!result.results.length && (
                <div className="release-filters">
                  <strong role="status">
                    {releases.length} {releases.length === 1 ? 'release' : 'releases'}
                  </strong>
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
                  {providers.length > 1 && (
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
                  {(text || provider || filter) && (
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
                        aria-label={'Download ' + r.title}
                        disabled={sending}
                        onClick={() => {
                          setChosen(token)
                          setClient(clients[0].id)
                          setError('')
                        }}
                      >
                        <ArrowDownToLine />
                        Download
                      </button>
                    )}
                  </div>
                )
              })}
            </>
          )}
        </>
      )}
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
  clearResults,
}: {
  request: Api
  path: string
  section: Target['section']
  seasons?: Show['seasons']
  disabled: boolean
  setBusy: (busy: boolean) => void
  clearResults: () => void
}) {
  const [client, setClient] = useState('')
  const [profile, setProfile] = useState('')
  const [season, setSeason] = useState('')
  const [proposal, setProposal] = useState<Proposal & { endpoint: string }>()
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [pending, setPending] = useState(false)
  function useOptions(key: string) {
    return useQuery({
      queryKey: ['admin', key],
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
    clearResults()
    try {
      if (confirmToken) {
        await request(endpoint, { confirmToken })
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
      <h3>Best match</h3>
      <p>
        {seasons
          ? 'Select an episode above or preview the first missing request. Choose a season to search for a new copy.'
          : 'Use the library title and profile to preview a release before adding it to the queue.'}
      </p>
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
            <option value="">First compatible by priority</option>
            {clients.data
              ?.filter((c) => c.enabled && c.type !== 'rtorrent')
              .map((c) => (
                <option key={c.id} value={c.id}>
                  {c.name}
                </option>
              ))}
          </select>
        </label>
        {seasons && (
          <label>
            New copy from
            <select
              value={season}
              disabled={disabled}
              onChange={(e) => {
                reset()
                setSeason(e.target.value)
              }}
            >
              <option value="">Any season</option>
              {seasons.map((s) => (
                <option key={s.seasonNumber} value={s.seasonNumber}>
                  Season {s.seasonNumber}
                </option>
              ))}
            </select>
          </label>
        )}
      </div>
      {(profiles.error || clients.error) && <p role="alert">Could not load preferences.</p>}
      <div className="best-options">
        <button disabled={disabled} onClick={() => act(path + '/search')}>
          Preview missing item
        </button>
        <button
          disabled={disabled}
          onClick={() => act(path + (season ? '/season/' + season : '') + '/redownload')}
        >
          Preview new copy
        </button>
      </div>
      {error && <p role="alert">{error}</p>}
      {pending && <p role="status">Checking…</p>}
      {notice && <p role="status">{notice}</p>}
      {proposal && (
        <div className="best-proposal">
          <strong>{proposal.release.title}</strong>
          <p className="release-quality">
            <b>{proposal.release.score} pts</b>
            <span>{proposal.profile}</span>
            <span>{proposal.release.quality?.name || 'Unknown quality'}</span>
            <span>{size(proposal.release.size)}</span>
            <span>{proposal.release.indexer}</span>
          </p>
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
