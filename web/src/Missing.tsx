import { StreamingBadges } from './StreamingBadges'
import { CatalogCover } from './CatalogCover'
import { useEffect, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Download, ListChecks, LoaderCircle, Search } from 'lucide-react'
import type { Context } from './Tools'
import { formatDate } from './formatDate'
import { useSort } from './useSort'
import { pausedRetriesPath } from './queue'
import { grouped, outcome, type Kind, type Wanted } from './wanted'
import './home.css'
import './missing.css'

const labels = { movies: 'Movies', tvshows: 'TV episodes', albums: 'Albums', books: 'Books' }
/** The server applies the same limit. */
const RUN_LIMIT = 25
type Match = {
  found: boolean
  /** Absent when the title could not be checked at all. */
  title?: string
  message?: string
  confirmToken?: string
  profile?: string
  client?: { name: string }
  release?: { title: string; score: number; indexer: string; quality: { name: string | null } }
}
type Run = {
  running: boolean
  total: number
  done: number
  found: number
  sent: number
  /** Left out because their automatic retries are paused. */
  paused: number
  current: string | null
  message: string | null
}

function text(error: unknown) {
  return error instanceof Error ? error.message : 'Check the server connection.'
}

function Row({
  row,
  context,
  nested,
  searching,
  changed,
}: {
  row: Wanted
  context: Context
  /** Inside a group, which already names the show or creator. */
  nested: boolean
  searching: boolean
  changed: () => Promise<unknown>
}) {
  const { request, user, writable } = context
  const [busy, setBusy] = useState(false)
  const [match, setMatch] = useState<Match>()
  const [note, setNote] = useState('')
  const [error, setError] = useState('')
  const check = row.search
  const active = busy || searching
  const upgrade = !!row.cutoff
  const episode = row.section === 'tvshows'
  const title = nested && episode ? (row.subtitle ?? '').replace(/^S\d+ /, '') : row.title
  const about = nested ? '' : [labels[row.section], row.subtitle].filter(Boolean).join(' · ')
  const review = check?.phase === 'suggested'
  const name = episode ? row.title + ' ' + row.subtitle : row.title
  const result = check && outcome(check)
  async function act(work: () => Promise<void>) {
    setBusy(true)
    setNote('')
    setError('')
    try {
      await work()
    } catch (e) {
      setError(text(e))
    }
    await changed()
    setBusy(false)
  }
  const search = () =>
    act(async () => {
      setMatch(undefined)
      const data = await request<Match>('missing/search', { itemId: row.itemId })
      if (data.confirmToken) setMatch(data)
      else if (!data.title) setNote(data.message || 'This title cannot be searched.')
    })
  const download = () =>
    act(async () => {
      const confirmToken = match!.confirmToken
      // Each match can be sent once. A failed attempt needs a new search.
      setMatch(undefined)
      await request('automation/confirm', { confirmToken })
    })
  return (
    <li className="wanted-row" data-nested={nested}>
      {!nested && <CatalogCover section={row.section} src={row.art} />}
      <div className="wanted-copy">
        <a href={'#/' + row.section + '/' + row.id}>{title}</a>
        {(about || upgrade) && (
          <small>
            {[about, upgrade && row.quality + ', cutoff ' + row.cutoff].filter(Boolean).join(' · ')}
          </small>
        )}
        {user.isAdmin && (
          <small className="wanted-check">
            {active
              ? 'Searching…'
              : row.downloading
                ? 'Downloading'
                : [
                    row.paused && !upgrade && 'Automatic retries paused',
                    check
                      ? 'Last searched ' + formatDate(check.checkedAt, 'relative')
                      : 'Not searched yet',
                    !match && result,
                  ]
                    .filter(Boolean)
                    .join(' · ')}
          </small>
        )}
      </div>
      {!nested && row.tmdbId && (
        <StreamingBadges
          request={request}
          kind={row.section === 'movies' ? 'movie' : 'tv'}
          title={row.title}
          id={String(row.tmdbId)}
        />
      )}
      {user.isAdmin &&
        writable &&
        (row.downloading ? (
          <a className="wanted-link" href="#/tools/activity">
            Activity
          </a>
        ) : check?.phase === 'hold' || check?.phase === 'sending' ? (
          <a className="wanted-link" href="#/tools/automation">
            Automation
          </a>
        ) : (
          !match && (
            <button
              disabled={active}
              aria-label={(review ? 'Review match for ' : 'Search now for ') + name}
              onClick={search}
            >
              {active ? <LoaderCircle className="spin" /> : review ? <ListChecks /> : <Search />}
              <span>{review ? 'Review match' : 'Search now'}</span>
            </button>
          )
        ))}
      {match?.release && (
        <div className="wanted-match">
          <div>
            <strong>{match.release.title}</strong>
            <small>
              {[
                match.release.quality.name,
                match.release.score + ' pts',
                match.release.indexer + ' → ' + match.client?.name,
              ]
                .filter(Boolean)
                .join(' · ')}
            </small>
            {upgrade && <small>Your current file stays. Review the new copy in Imports.</small>}
          </div>
          <button onClick={() => setMatch(undefined)}>Close</button>
          <button className="primary" disabled={busy} onClick={download}>
            <Download />
            Download
          </button>
        </div>
      )}
      {note && <p role="status">{note}</p>}
      {error && <p role="alert">{error}</p>}
    </li>
  )
}

export default function Missing({ context }: { context: Context }) {
  const { request, enabled, user, writable } = context
  const cache = useQueryClient()
  const [upgrades, setUpgrades] = useState(
    () => user.isAdmin && new URLSearchParams(location.hash.split('?')[1]).get('view') === 'cutoff'
  )
  const [term, setTerm] = useState('')
  const [section, setSection] = useState('')
  const [{ q, offset }, setPage] = useState({ q: '', offset: 0 })
  const [error, setError] = useState('')
  const [started, setStarted] = useState(false)
  const order = useSort('missing', context)
  const sections = (Object.keys(labels) as Kind[]).filter(
    (kind) => enabled.includes(kind) && (!upgrades || kind === 'movies' || kind === 'tvshows')
  )
  const chosen = sections.find((kind) => kind === section)
  useEffect(() => {
    const timer = setTimeout(() => setPage({ q: term, offset: 0 }), 200)
    return () => clearTimeout(timer)
  }, [term])
  const path =
    (upgrades ? 'missing/cutoff?' : 'missing?') +
    new URLSearchParams({
      sections: chosen || sections.join(','),
      q,
      offset: String(offset),
      sort: order.sort,
    })
  const list = useQuery({
    queryKey: ['library', user.id, path],
    queryFn: ({ signal }) => request<{ items: Wanted[]; total: number }>(path, undefined, signal),
  })
  const run = useQuery({
    enabled: user.isAdmin,
    queryKey: ['missing-run', user.id],
    queryFn: ({ signal }) => request<Run | null>('missing/search-all', undefined, signal),
    refetchInterval: ({ state }) => (state.data?.running ? 2000 : false),
    staleTime: 0,
  })
  const { data } = list
  const progress = run.data
  const running = !!progress?.running
  const done = progress?.done
  const refreshed = () =>
    Promise.all([
      list.refetch(),
      ...['activity', 'activityCounts', 'dashboard-queue'].map((key) =>
        cache.invalidateQueries({ queryKey: [key, user.id] })
      ),
    ])
  // Each finished title has a new result to show.
  useEffect(() => {
    if (running) setStarted(true)
    if (running || started) void refreshed()
  }, [running, done])
  function show(next: boolean) {
    setUpgrades(next)
    setPage({ q, offset: 0 })
    setError('')
    history.replaceState(null, '', '#/tools/missing' + (next ? '?view=cutoff' : ''))
  }
  const ids = data?.items.filter((row) => !row.downloading).map((row) => row.itemId) ?? []
  async function searchAll() {
    setError('')
    try {
      cache.setQueryData(
        ['missing-run', user.id],
        await request<Run>('missing/search-all', { itemIds: ids })
      )
    } catch (e) {
      setError(text(e))
    }
  }
  const row = (item: Wanted, nested: boolean) => (
    <Row
      key={item.itemId}
      row={item}
      nested={nested}
      context={context}
      searching={running && progress?.current === item.itemId}
      changed={refreshed}
    />
  )
  const noun = upgrades ? 'below cutoff' : 'missing'
  return (
    <section className="wanted" aria-label={upgrades ? 'Cutoff unmet' : 'Missing media'}>
      {user.isAdmin && (
        <div className="subtabs" role="group" aria-label="Wanted">
          <button aria-pressed={!upgrades} onClick={() => show(false)}>
            Missing
          </button>
          <button aria-pressed={upgrades} onClick={() => show(true)}>
            Cutoff unmet
          </button>
        </div>
      )}
      <div className="home-tools">
        <input
          type="search"
          aria-label="Search missing titles"
          placeholder={upgrades ? 'Filter titles below cutoff' : 'Search missing titles'}
          maxLength={200}
          value={term}
          onChange={(e) => setTerm(e.target.value)}
        />
        <select
          aria-label="Media type"
          value={chosen ?? ''}
          onChange={(e) => {
            setSection(e.target.value)
            setPage({ q, offset: 0 })
          }}
        >
          <option value="">All media</option>
          {sections.map((k) => (
            <option key={k} value={k}>
              {labels[k]}
            </option>
          ))}
        </select>
        <select
          aria-label="Sort missing titles"
          value={order.sort}
          onChange={(e) => {
            order.change(e.target.value)
            setPage({ q, offset: 0 })
          }}
        >
          {order.options.map((name) => (
            <option key={name}>{name}</option>
          ))}
        </select>
      </div>
      <p>
        {upgrades
          ? 'Followed movies and episodes whose file is below the cutoff of their quality profile.'
          : 'Wanted titles without a file. Upcoming episodes appear after they air.'}
      </p>
      {(list.error || order.error) && (
        <p role="alert">
          {list.error?.message || order.error}
          {list.error && <button onClick={() => void list.refetch()}>Retry</button>}
        </p>
      )}
      {list.isPending && <p role="status">Loading titles…</p>}
      {data && (
        <>
          <div className="wanted-bar">
            <p role="status">
              {data.total
                ? data.total.toLocaleString() + ' ' + noun
                : q || chosen
                  ? 'No titles match these filters.'
                  : upgrades
                    ? 'Every followed file meets its cutoff.'
                    : 'No missing titles found.'}
            </p>
            {user.isAdmin && writable && !!ids.length && (
              <button disabled={running} onClick={searchAll}>
                {running ? <LoaderCircle className="spin" /> : <Search />}
                {ids.length > RUN_LIMIT
                  ? 'Search ' + RUN_LIMIT + ' of ' + ids.length + ' visible'
                  : 'Search all visible'}
              </button>
            )}
          </div>
          {error && <p role="alert">{error}</p>}
          {started && progress && (
            <div className="wanted-run" role="status">
              <span>
                {running
                  ? 'Searching ' +
                    Math.min(progress.done + 1, progress.total) +
                    ' of ' +
                    progress.total
                  : 'Searched ' + progress.done + ' of ' + progress.total}
                {' · ' + (progress.found - progress.sent) + ' to review'}
                {!!progress.sent && ' · ' + progress.sent + ' sent'}
                {!!progress.paused && (
                  <>
                    {' · ' + progress.paused + ' skipped, '}
                    <a href={pausedRetriesPath}>retries paused</a>
                  </>
                )}
              </span>
              {running && <progress max={progress.total} value={progress.done} />}
              {progress.message && <span role="alert">Stopped. {progress.message}</span>}
            </div>
          )}
          {user.isAdmin && writable && !!ids.length && (
            <p className="wanted-hint">
              A run checks up to {RUN_LIMIT} titles, longest unchecked first. Libraries set to{' '}
              <a href="#/tools/automation">Automatic</a> send matches to your client. Others wait
              for your review. Titles with paused retries are skipped, but you can search each one by
              itself.
            </p>
          )}
          <div className="wanted-groups">
            {grouped(data.items).map(({ key, first, seasons }) =>
              first.groupTotal === 1 ? (
                <ul key={key}>{row(first, false)}</ul>
              ) : (
                <section key={key} aria-label={first.groupTitle}>
                  <header>
                    <CatalogCover section={first.section} src={first.art} />
                    <div className="wanted-copy">
                      <h2>
                        {first.section === 'tvshows' ? (
                          <a href={'#/tvshows/' + first.groupId}>{first.groupTitle}</a>
                        ) : (
                          <a
                            href={
                              '#/' +
                              (first.section === 'albums' ? 'artists' : 'authors') +
                              '/' +
                              first.groupId
                            }
                          >
                            {first.groupTitle}
                          </a>
                        )}
                      </h2>
                      <small>
                        {labels[first.section]} · {first.groupTotal.toLocaleString()} {noun}
                      </small>
                    </div>
                    {first.tmdbId && (
                      <StreamingBadges
                        request={request}
                        kind="tv"
                        title={first.title}
                        id={String(first.tmdbId)}
                      />
                    )}
                  </header>
                  {seasons.map(({ season, total, rows }) => (
                    <div key={season}>
                      {season !== null && (
                        <h3>
                          {season ? 'Season ' + season : 'Specials'} <span>· {total}</span>
                        </h3>
                      )}
                      <ul>{rows.map((item) => row(item, true))}</ul>
                    </div>
                  ))}
                </section>
              )
            )}
          </div>
          {(offset > 0 || data.total > 50) && (
            <div className="home-heading">
              <button disabled={!offset} onClick={() => setPage({ q, offset: offset - 50 })}>
                Previous
              </button>
              <span>Page {offset / 50 + 1}</span>
              <button
                disabled={offset + 50 >= data.total}
                onClick={() => setPage({ q, offset: offset + 50 })}
              >
                Next
              </button>
            </div>
          )}
        </>
      )}
    </section>
  )
}
