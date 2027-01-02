import { useEffect, useRef, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Search as Lens, ArrowDownToLine, Check, Pencil, RefreshCw } from 'lucide-react'
import type { Api } from './api'
import type { Target } from './types'
import {
  DEFAULT_SORT,
  NO_FILTERS,
  SORTS,
  activeFilters,
  filterReleases,
  sortReleases,
  withoutValue,
  type Release,
} from './releases'
import { BestMatch, type Preference } from './BestMatch'
import { ReleaseColumns, ReleaseControls } from './ReleaseControls'
import { focusResult } from './focusResult'
import { ReleaseMetrics, ReleaseQuality, ReleaseTitle } from './ReleaseFacts'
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
  /** Null for a whole show, which has no single file. */
  hasFile?: boolean | null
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
  // Best match comes first. The list searches the indexers only once someone opens it.
  const [best, setBest] = useState(!!linked && writable)
  // Stays mounted once opened, so a match and its options survive a look at the list.
  const [bestOpened, setBestOpened] = useState(best)
  const [round, setRound] = useState(0)
  const [preference, setPreference] = useState<Preference>({ profile: '', client: '' })
  const [query, setQuery] = useState(() => episodeQuery(initialQuery, initialEpisode?.code))
  const [editing, setEditing] = useState(!linked || !initialQuery.trim())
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
  const original = episodeQuery(initialQuery, selectedCode)
  // The target comes from the library, never from the editable search string.
  const [submitted, submit] = useState<{ query: string; refresh?: boolean } | null>(
    !best && (linked || autoSearch) && query.trim() ? { query } : null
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
  const [filters, setFilters] = useState(NO_FILTERS)
  const [sort, setSort] = useState(DEFAULT_SORT)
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
      // Sorting and the other filters carry over to the next episode or spelling.
      setFilters((current) => ({ ...current, text: '' }))
    }
    // Unless someone edited the text, the server searches for the stored title, as it does for
    // Best match. It also knows the artist, the author and other numbering.
    const text = submitted.query.trim()
    const q = path && text === original.trim() ? '' : 'q=' + encodeURIComponent(text)
    request<Result>(
      (path ? path + '/releases?includeClients=true' + (q && '&') : 'indexers/search?') + q,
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
  // Set at once, so a second press before the next render sends nothing.
  const grabbing = useRef(false)
  const unsent = useRef<string>(undefined)
  async function grab() {
    if (!chosen || !client || busy || sending || grabbing.current || !writable) return
    grabbing.current = true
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
      const sent = result?.results.find((r) => r.token === chosen)?.title
      if (sent) setQueued((items) => [...items, sent])
      setChosen('')
    } catch (e) {
      unsent.current = result?.results.find((r) => r.token === chosen)?.title
      setError(e instanceof Error ? e.message : 'Check the download client before retrying.')
      setChosen('')
    } finally {
      setSending(false)
      grabbing.current = false
      // A match found earlier is out of date, sent or not. The tab looks again when it is opened.
      setRound((n) => n + 1)
      setBestOpened(false)
    }
  }
  const all = result?.results ?? []
  const filterCount = activeFilters(filters)
  const seeders = all.some((r) => r.protocol === 'torrent')
  const releases = sortReleases(filterReleases(all, filters), sort)
  const unknown = withoutValue(releases, sort.key)
  const silent = result?.skippedIndexers ?? []
  const nobody = !!result?.sources && silent.length === result.sources
  // An edited search also applies to Best match. A whole show picks its own episode, so
  // there the text would not name the right one.
  const wholeShow = target?.section === 'tvshows' && !episode
  const searched = (submitted?.query ?? query).trim()
  const edited = !wholeShow && searched && searched !== original.trim() ? searched : undefined
  const refreshing = useRef<HTMLButtonElement>(null)
  const retrying = useRef(false)
  const refresh = submitted && (
    <button
      ref={refreshing}
      className="icon refresh-releases"
      aria-label="Refresh releases"
      title="Search again for new releases"
      disabled={busy || sending}
      onClick={() => submit({ query: submitted.query, refresh: true })}
    >
      <RefreshCw />
    </button>
  )
  const retry = submitted && (
    <button
      disabled={busy || sending}
      onClick={() => {
        retrying.current = true
        submit({ query: submitted.query, refresh: true })
      }}
    >
      Try again
    </button>
  )
  // Keyboard users keep their place when a row swaps its button for a confirmation.
  const confirming = useRef<HTMLButtonElement>(null)
  const list = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (chosen) confirming.current?.focus()
  }, [chosen])
  const added = useRef<HTMLSpanElement>(null)
  useEffect(() => {
    if (queued.length) focusResult(added.current)
  }, [queued])
  const problem = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (error) focusResult(problem.current)
  }, [error])
  const downloadOf = (title: string) =>
    list.current?.querySelector<HTMLElement>(
      `[aria-label="${CSS.escape('Download ' + title)}"]`
    ) ?? null
  // Trying again removes its button too. Go on at the release that was not sent, if it is still there.
  useEffect(() => {
    if (busy || !retrying.current) return
    retrying.current = false
    focusResult((unsent.current && downloadOf(unsent.current)) || refreshing.current)
  }, [busy])
  function cancel(title: string) {
    setChosen('')
    requestAnimationFrame(() => downloadOf(title)?.focus())
  }
  function showAll() {
    if (!submitted && query.trim()) submit({ query })
    setBest(false)
  }
  return (
    <section className="release-view">
      {linked && (
        <div className="release-tools">
          {writable && (
            <div role="group" aria-label="Search mode" className="release-modes">
              <button
                disabled={sending}
                aria-pressed={best}
                onClick={() => {
                  setBestOpened(true)
                  setBest(true)
                }}
              >
                Best match
              </button>
              <button disabled={sending} aria-pressed={!best} onClick={showAll}>
                All releases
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
                // Hiding the field drops text that was never searched for.
                if (editing) setQuery(submitted?.query ?? original)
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
      {bestOpened && writable && path && target && (
        <BestMatch
          key={[path, edited, round].join('|')}
          path={path}
          query={edited}
          request={request}
          section={target.section}
          active={best}
          ready={!show.isLoading && !busy}
          sending={sending}
          setSending={setSending}
          seasons={episode ? undefined : show.data?.seasons}
          hasFile={
            selected
              ? selected.hasFile || !!selected.episodeFileId
              : (result?.hasFile ?? (target.section === 'tvshows' ? undefined : hasFile))
          }
          preference={preference}
          setPreference={setPreference}
          episodeName={(id) => {
            const e = episodes.find((e) => e.id === id)
            return e && [e.code, e.title].filter(Boolean).join(' ')
          }}
          episodeCode={(id) =>
            !id || id === episode ? selectedCode : episodes.find((e) => e.id === id)?.code
          }
          onQueued={(title) => {
            setQueued((items) => [...items, title])
            refreshQueue()
          }}
          onCompare={() => {
            setFilters((current) => ({ ...current, matchesOnly: false }))
            showAll()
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
              onChange={(e) => setQuery(e.target.value)}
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
          // The alert announces the message, so the group that takes the focus has its own short name.
          <div role="group" aria-label="Error" ref={problem} tabIndex={-1}>
            <p role="alert">
              {error} {retry}
            </p>
          </div>
        )}
        {result && !result.sources && (
          <p>
            No active search indexers. Enable one in <a href="#/tools/indexers">Settings</a>.{' '}
            {refresh}
          </p>
        )}
        {result && nobody && !all.length && (
          <div className="release-empty">
            <strong>No indexer answered</strong>
            <p>{silent.join(', ')} did not respond. This says nothing about the title.</p>
            {retry}
          </div>
        )}
        {result && result.sources > 0 && !(nobody && !all.length) && (
          <>
            {silent.length > 0 && (
              <p className="release-partial" role="status">
                <span>{silent.join(', ')} did not answer. More releases may exist.</span>
                {retry}
              </p>
            )}
            <div className="release-summary">
              <div role="status">
                {busy ? (
                  'Searching indexers…'
                ) : (
                  <strong>
                    {filterCount > 0 && releases.length + ' of '}
                    {all.length} {all.length === 1 ? 'release' : 'releases'}
                  </strong>
                )}
                {path && result.profile && <span> · {result.profile}</span>}
                {editing && submitted && query.trim() !== submitted.query.trim() && (
                  <span> · for “{submitted.query}”</span>
                )}
              </div>
              {(filterCount > 0 || sort.key !== DEFAULT_SORT.key) && (
                <button
                  className="release-reset"
                  disabled={sending}
                  onClick={() => {
                    setFilters(NO_FILTERS)
                    setSort(DEFAULT_SORT)
                  }}
                >
                  Reset
                </button>
              )}
              {refresh}
            </div>
            {(all.length > 1 || filterCount > 0) && (
              <ReleaseControls
                releases={all}
                filters={filters}
                setFilters={setFilters}
                sort={sort}
                setSort={setSort}
                seeders={seeders}
                ranked={!!path}
                disabled={sending}
              />
            )}
            {!all.length && (
              <div className="release-empty">
                <strong>No releases found</strong>
                <p>Try a shorter title or another spelling.</p>
                {linked && !editing && (
                  <button onClick={() => setEditing(true)}>
                    <Pencil />
                    Change search
                  </button>
                )}
              </div>
            )}
            {all.length > 0 && !releases.length && (
              <div className="release-empty">
                <p>No releases match these filters.</p>
                <button onClick={() => setFilters(NO_FILTERS)}>Clear filters</button>
              </div>
            )}
            {unknown > 0 && (
              <p className="release-unknown">
                {unknown === releases.length
                  ? 'The indexers did not report ' + SORTS[sort.key].label.toLowerCase() + '.'
                  : unknown +
                    ' without reported ' +
                    SORTS[sort.key].label.toLowerCase() +
                    (unknown === 1 ? ' comes last.' : ' come last.')}
              </p>
            )}
            <div className="release-list" data-seeders={seeders} ref={list}>
              {releases.length > 1 && (
                <ReleaseColumns sort={sort} setSort={setSort} seeders={seeders} />
              )}
              {releases.map((r, i) => {
                const clients = result.clients.filter((c) => c.protocol === r.protocol)
                const token = r.token
                return (
                  <div key={token ?? r.title + i} className="release-item">
                    <div className="release-name">
                      <ReleaseTitle title={r.title} />
                      {r.quality && (
                        <p className="release-quality">
                          <b data-rejected={r.accepted === false}>
                            {r.accepted ? 'Match' : 'Review'} · {r.score} pts
                          </b>
                          <ReleaseQuality release={r} />
                        </p>
                      )}
                      <p className="release-meta">
                        <span>{r.protocol === 'usenet' ? 'Usenet' : 'Torrent'}</span>
                        <span>{r.indexer}</span>
                        {r.customFormats?.map((f) => (
                          <span key={f.name}>
                            {f.name} {f.score > 0 ? '+' : ''}
                            {f.score}
                          </span>
                        ))}
                      </p>
                      {Boolean(r.rejections?.length) && (
                        <p className="release-reason">{r.rejections?.join(' · ')}</p>
                      )}
                    </div>
                    <ReleaseMetrics release={r} seeders={seeders} />
                    {!writable ? null : !token ? (
                      <small className="release-action">External link</small>
                    ) : queued.includes(r.title) ? (
                      <span
                        role="status"
                        className="release-action release-queued"
                        ref={r.title === queued.at(-1) ? added : undefined}
                        tabIndex={-1}
                      >
                        <Check />
                        Queued
                      </span>
                    ) : !clients.length ? (
                      <small className="release-action">No matching client</small>
                    ) : chosen === token ? (
                      <div className="release-confirm">
                        {clients.length === 1 ? (
                          <span>
                            {r.accepted === false &&
                              (r.rejections?.[0] ?? 'Does not meet the profile') + '. '}
                            Sends to {clients[0].name}
                          </span>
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
                        <button ref={confirming} disabled={sending} onClick={() => cancel(r.title)}>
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
                        className="release-action release-download"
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
            </div>
          </>
        )}
      </div>
    </section>
  )
}
