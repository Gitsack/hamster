import { useEffect, useRef, useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Bookmark,
  BookmarkCheck,
  Download,
  ArrowUpRight,
  BookOpen,
  Check,
  ChevronRight,
  ChevronDown,
  Film,
  Globe,
  Music2,
  Library,
  Plus,
  Search,
  Tv,
} from 'lucide-react'
import type { Api } from './api'
import { LibraryDialog } from './LibraryDialog'
import { sections, type Section } from './types'
import Explore from './Explore'
import { useExploreSaves, type ExploreSaves } from './useExploreSaves'
import { CatalogCover } from './CatalogCover'
import { StreamingBadges } from './StreamingBadges'
import Releases from './Search'
import { Sheet, type Pager } from './Sheet'
import { DetailHero } from './DetailHero'
import { ReleaseDialog } from './ReleaseDialog'
import EditionCatalog, { type EditionKind } from './EditionCatalog'
import {
  RequestBadge,
  StatusAction,
  StatusBadge,
  statusTarget,
  useLibraryStatus,
  useQuickAdd,
  useQuickRequest,
  type Candidate,
} from './LibraryStatus'
import { canRequest, isRequestSection } from './requestState'
import { ProviderAlert } from './ProviderAlert'
import { useLeftover } from './useLeftover'
import './discover.css'
import { isTmdbArtwork, releaseGroupCover } from './artwork'

type Props = {
  userId: string
  admin?: boolean
  request: Api
  writable: boolean
  refresh: () => void
  enabled?: Section[]
}
type VideoInfo = {
  genres?: string[]
  rating?: number
}
export type Match = VideoInfo & {
  saved?: boolean
  title: string
  year?: number
  creator?: string
  creatorId?: string
  image?: string
  overview?: string
  providerId?: string
  libraryId?: string
}

// Keep the opened row stable if another feed finishes loading or a save reshuffles it.
export function usePreviewSelection<T = Match>() {
  const [selection, setSelection] = useState<{ items: T[]; index: number }>()
  useEffect(() => {
    const reset = () => setSelection(undefined)
    window.addEventListener('hashchange', reset)
    return () => window.removeEventListener('hashchange', reset)
  }, [])
  function choose(items?: T[], index = 0) {
    setSelection(items ? { items, index } : undefined)
  }
  const pager =
    selection && selection.items.length > 1
      ? {
          index: selection.index,
          total: selection.items.length,
          go: (index: number) => choose(selection.items, index),
        }
      : undefined
  return { selected: selection?.items[selection.index], choose, pager }
}
const labels = {
  movies: 'Movies',
  tvshows: 'TV shows',
  albums: 'Albums',
  artists: 'Artists',
  books: 'Books',
  authors: 'Authors',
  tracks: 'Tracks',
  musicvideos: 'Music videos',
  audiobooks: 'Audiobooks',
  comics: 'Comics',
  manga: 'Manga',
  magazines: 'Magazines',
}
// Kinds that share a library with films or books.
const editions: Record<Extra, { kind: EditionKind; section: Section }> = {
  musicvideos: { kind: 'musicvideo', section: 'movies' },
  audiobooks: { kind: 'audiobook', section: 'books' },
  comics: { kind: 'comic', section: 'books' },
  manga: { kind: 'manga', section: 'books' },
  magazines: { kind: 'magazine', section: 'books' },
}
const isExtra = (kind: string): kind is Extra => Object.hasOwn(editions, kind)
type Extra = 'musicvideos' | 'audiobooks' | 'comics' | 'manga' | 'magazines'
type Mode = Section | Extra | 'tracks' | 'direct'
const media = {
  movies: 'movies',
  tvshows: 'tv',
  albums: 'music',
  artists: 'music',
  tracks: 'music',
  books: 'books',
  authors: 'books',
  musicvideos: 'movies',
  audiobooks: 'books',
  comics: 'books',
  manga: 'books',
  magazines: 'books',
  direct: 'direct',
} as const
const providers = { movies: 'TMDB', tv: 'TMDB', music: 'MusicBrainz', books: 'Open Library' }
const tabs = [
  { title: 'Movies', icon: Film, options: ['movies', 'musicvideos'] },
  { title: 'TV shows', icon: Tv, options: ['tvshows'] },
  { title: 'Music', icon: Music2, options: ['artists', 'albums', 'tracks'] },
  {
    title: 'Books',
    icon: BookOpen,
    options: ['books', 'authors', 'audiobooks', 'comics', 'manga', 'magazines'],
  },
  { title: 'Direct', icon: Globe, options: ['direct'] },
] as const

export default function Discover({ enabled, ...props }: Props) {
  const [route, query] = location.hash.split('?')
  const selected = route.split('/').at(-1) as Mode
  const allowed = (kind: Mode) =>
    kind === 'direct' ||
    (enabled ?? sections).includes(
      kind === 'tracks' ? 'albums' : isExtra(kind) ? editions[kind].section : kind
    )
  function setSelected(option: Mode) {
    location.hash = '/tools/discover/' + option
  }
  const kind =
    Object.hasOwn(media, selected) && allowed(selected)
      ? selected
      : ((enabled ?? sections)[0] ?? 'direct')
  const group = tabs.find((tab) => tab.options.some((option) => option === kind))!
  const [term, setTerm] = useState(() => new URLSearchParams(query).get('q')?.slice(0, 128) ?? '')
  const [busy, setBusy] = useState(false)
  const fields = { request: props.request, term, setTerm, busy, setBusy }
  return (
    <section className="discover">
      <div className="section-tabs media-tabs" role="group" aria-label="Search source">
        {tabs.map(({ title, icon: Icon, options }) => {
          const option = options.find(allowed)
          return (
            option && (
              <button
                key={title}
                aria-pressed={group.title === title}
                disabled={busy}
                onClick={() => {
                  if (group.title !== title) setSelected(option)
                }}
              >
                <Icon />
                {title}
              </button>
            )
          )
        })}
      </div>
      {group.options.length > 1 && (
        <div className="subtabs" role="group" aria-label="Search for">
          {group.options.map(
            (option) =>
              option !== 'direct' &&
              allowed(option) && (
                <button
                  key={option}
                  disabled={busy}
                  aria-pressed={kind === option}
                  onClick={() => setSelected(option)}
                >
                  {labels[option]}
                </button>
              )
          )}
        </div>
      )}
      {kind === 'direct' ? (
        <Releases request={props.request} writable={props.writable} initialQuery={term} />
      ) : kind === 'tracks' ? (
        <TrackSearch
          {...fields}
          writable={props.writable}
          findAlbum={(name) => {
            setTerm(name.slice(0, 128))
            setSelected('albums')
          }}
        />
      ) : isExtra(kind) ? (
        <EditionCatalog
          key={kind}
          {...fields}
          kind={editions[kind].kind}
          writable={props.writable}
          refresh={props.refresh}
        />
      ) : (
        <Catalog key={kind} {...props} {...fields} kind={kind} />
      )}
    </section>
  )
}

type Fields = {
  request: Api
  term: string
  setTerm: (term: string) => void
  busy: boolean
  setBusy: (busy: boolean) => void
}
type Track = {
  musicbrainzId: string
  title: string
  artistName: string
  albumTitle?: string
  albumMusicbrainzId?: string
  albumId?: string
  duration?: number
}
function TrackSearch({
  request,
  term,
  setTerm,
  findAlbum,
  writable,
}: Fields & { writable: boolean; findAlbum: (name: string) => void }) {
  const { selected, choose, pager } = usePreviewSelection<Track>()
  const [download, setDownload] = useState(false)
  const [artist, setArtist] = useState('')
  const [search, setSearch] = useState('')
  const tracks = useQuery({
    queryKey: ['discover-tracks', search],
    queryFn: ({ signal }) => request<Track[]>('tracks/search?' + search, undefined, signal),
    enabled: !!search,
    refetchOnWindowFocus: false,
  })
  const busy = tracks.isFetching
  return (
    <>
      <form
        className="discover-search tracks"
        onSubmit={(e) => {
          e.preventDefault()
          const q = String(new URLSearchParams({ q: term.trim(), artist: artist.trim() }))
          if (search === q) void tracks.refetch()
          else setSearch(q)
        }}
      >
        <input
          type="search"
          value={term}
          maxLength={128}
          aria-label="Track title"
          placeholder="Track title"
          onChange={(e) => {
            setTerm(e.target.value)
            setSearch('')
          }}
        />
        <input
          value={artist}
          maxLength={128}
          aria-label="Artist"
          placeholder="Artist (optional)"
          onChange={(e) => {
            setArtist(e.target.value)
            setSearch('')
          }}
        />
        <button className="primary" disabled={busy || term.trim().length < 2}>
          <Search />
          {busy ? 'Searching…' : 'Search'}
        </button>
      </form>
      {tracks.error ? (
        <ProviderAlert error={tracks.error} retry={() => void tracks.refetch()} />
      ) : !tracks.data ? (
        <p>Search MusicBrainz by track title.</p>
      ) : !tracks.data.length ? (
        <p>No tracks found. Try a shorter title.</p>
      ) : (
        tracks.data.map((hit, index, results) => (
          <button
            key={hit.musicbrainzId}
            className="discover-track"
            onClick={() => choose(results, index)}
          >
            <Music2 />
            <span>
              <strong>{hit.title}</strong>
              <span>{[hit.artistName, hit.albumTitle].filter(Boolean).join(' · ')}</span>
            </span>
            {hit.albumId && <small>In library</small>}
            {!!hit.duration && <small>{trackLength(hit.duration)}</small>}
            <ChevronRight />
          </button>
        ))
      )}
      {selected && (
        <Sheet
          title="Track details"
          pager={download ? undefined : pager}
          close={() => {
            choose()
            setDownload(false)
          }}
        >
          <DetailHero
            key={selected.musicbrainzId}
            section="albums"
            title={selected.title}
            image={
              selected.albumMusicbrainzId
                ? releaseGroupCover(selected.albumMusicbrainzId)
                : undefined
            }
            subtitle={[
              selected.artistName,
              selected.albumTitle,
              selected.duration ? trackLength(selected.duration) : null,
            ]
              .filter(Boolean)
              .join(' · ')}
            request={request}
          >
            <div className="item-actions catalog-actions">
              <button
                className="primary"
                title="Download options"
                aria-label="Download options"
                onClick={() => setDownload(true)}
              >
                <Download />
                Download options
              </button>
              {selected.albumId ? (
                <a
                  className="discover-source"
                  title="Open album"
                  aria-label="Open album"
                  href={'#/albums/' + selected.albumId}
                >
                  Open album <Library />
                </a>
              ) : (
                selected.albumTitle && (
                  <button
                    title="Find album"
                    aria-label="Find album"
                    onClick={() => findAlbum(selected.albumTitle!)}
                  >
                    <Search />
                    Find album
                  </button>
                )
              )}
              <a
                className="discover-source"
                title="MusicBrainz"
                aria-label="MusicBrainz"
                href={
                  'https://musicbrainz.org/recording/' + encodeURIComponent(selected.musicbrainzId)
                }
                target="_blank"
                rel="noreferrer"
              >
                MusicBrainz <ArrowUpRight />
              </a>
            </div>
          </DetailHero>
        </Sheet>
      )}
      {selected && download && (
        <ReleaseDialog
          request={request}
          writable={writable}
          initialQuery={[selected.artistName, selected.title].filter(Boolean).join(' ')}
          close={() => setDownload(false)}
        />
      )}
    </>
  )
}

function trackLength(seconds: number) {
  return Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0')
}

function Catalog({
  userId,
  admin,
  request,
  writable,
  refresh,
  kind,
  term,
  setTerm,
  busy,
  setBusy,
}: Props & Fields & { kind: Section }) {
  const cache = useQueryClient()
  const { selected, choose: preview, pager } = usePreviewSelection()
  const saves = useExploreSaves(request, userId, kind === 'movies' ? 'movie' : 'tv')
  const [manual, setManual] = useState(false)
  // A result the one-click add cannot complete, such as an album without an artist.
  const [draft, setDraft] = useState<Match>()
  const [added, setAdded] = useState<Record<string, string>>({})
  const [hits, setHits] = useState<Match[]>()
  const [error, setError] = useState<unknown>()
  const [success, setSuccess] = useState<{ title: string; id: string }>()
  const searchRef = useRef<AbortController | null>(null)
  useEffect(() => () => searchRef.current?.abort(), [])
  const provider = providers[media[kind]]
  const video = kind === 'movies' || kind === 'tvshows'

  function choose(items?: Match[], index?: number) {
    preview(items, index)
    setManual(false)
    setError(undefined)
    setSuccess(undefined)
  }
  async function search(e?: FormEvent) {
    e?.preventDefault()
    if (!term.trim() || busy) return
    const abort = new AbortController()
    searchRef.current = abort
    setBusy(true)
    choose()
    setHits(undefined)
    try {
      setHits(
        await request<Match[]>(
          'discovery/search?kind=' + kind + '&q=' + encodeURIComponent(term.trim()),
          undefined,
          abort.signal
        )
      )
    } catch (err) {
      if (!abort.signal.aborted) setError(err)
    } finally {
      setBusy(false)
    }
  }
  useEffect(() => {
    if (new URLSearchParams(location.hash.split('?')[1]).get('lookup') === '1' && term)
      void search()
  }, [])
  const status = useLibraryStatus(request, kind, hits?.map((hit) => hit.providerId) ?? [])
  const quick = useQuickAdd(request, kind, status.defaults, quickAdded, (_, message) =>
    setError(message)
  )
  const libraryId =
    (selected &&
      (selected.libraryId ||
        (selected.providerId &&
          (added[selected.providerId] || status.items[selected.providerId]?.libraryId)))) ||
    undefined
  function quickAdded(item: Candidate, id: string) {
    const providerId = item.providerId!
    setAdded((previous) => ({ ...previous, [providerId]: id }))
    if (video) void cache.invalidateQueries({ queryKey: ['explore', userId, kind] })
    setError(undefined)
    setSuccess({ title: item.title, id })
    refresh()
  }
  function onAdded(title: string, id: string) {
    if (selected?.providerId) {
      const providerId = selected.providerId
      setAdded((previous) => ({ ...previous, [providerId]: id }))
      if (video) void cache.invalidateQueries({ queryKey: ['explore', userId, kind] })
    }
    choose()
    setSuccess({ title, id })
    refresh()
  }
  return (
    <>
      <form onSubmit={search} className="discover-search">
        <input
          aria-label="Search catalog"
          type="search"
          placeholder={'Search ' + labels[kind].toLowerCase()}
          maxLength={128}
          value={term}
          disabled={busy}
          onChange={(e) => {
            setTerm(e.target.value)
            setHits(undefined)
            choose()
          }}
        />
        <button aria-label="Search" className="primary" disabled={busy || !term.trim()}>
          <Search />
          <span>{busy ? 'Searching…' : 'Search'}</span>
        </button>
        <button
          className="manual-add"
          type="button"
          aria-label="Add manually"
          title="Add manually"
          onClick={() => setManual(true)}
          disabled={busy || !writable}
        >
          <Plus />
          <span>Add manually</span>
        </button>
      </form>
      <div className="discover-top">
        <p aria-live="polite">
          {hits
            ? hits.length
              ? hits.length + (hits.length === 1 ? ' match' : ' matches')
              : success
                ? provider
                : 'No matches. Try fewer words.'
            : busy
              ? 'Searching ' + provider + '…'
              : video && !term
                ? ''
                : provider}
        </p>
      </div>
      {success && (
        <p role="status">
          <Check /> {success.title} added.{' '}
          <a href={'#/' + kind + '/' + success.id}>
            Open <ArrowUpRight />
          </a>
        </p>
      )}
      {!hits && !term && video && (
        <Explore
          saves={saves}
          userId={userId}
          admin={admin}
          request={request}
          kind={kind}
          choose={choose}
          added={added}
          writable={writable}
          onAdded={quickAdded}
          onAddError={(_, message) => setError(message)}
        />
      )}
      {hits?.map((hit, i) => {
        const entry = hit.providerId ? status.items[hit.providerId] : undefined
        const local = hit.providerId && added[hit.providerId]
        const state =
          entry ??
          (local
            ? {
                status: 'available' as const,
                libraryId: local,
                downloadId: null,
                files: 0,
                total: 0,
              }
            : undefined)
        return (
          <div className="discover-result" key={hit.providerId ?? i}>
            <button className="discover-open" onClick={() => choose(hits, i)}>
              <CatalogCover section={kind} src={hit.image} />
              <span className="discover-caption">
                <strong>{hit.title}</strong>
                <small>{[hit.creator, hit.year].filter(Boolean).join(' · ')}</small>
                {hit.overview && <span className="discover-summary">{hit.overview}</span>}
                {video && hit.providerId && (
                  <StreamingBadges
                    request={request}
                    kind={kind === 'movies' ? 'movie' : 'tv'}
                    id={hit.providerId}
                    title={hit.title}
                  />
                )}
              </span>
            </button>
            <div className="discover-state">
              <StatusBadge entry={state} />
              <StatusAction
                section={kind}
                title={hit.title}
                entry={state}
                add={
                  writable
                    ? () => (quick.ready(hit) ? quick.mutation.mutate(hit) : setDraft(hit))
                    : undefined
                }
                busy={
                  quick.mutation.isPending &&
                  quick.mutation.variables?.providerId === hit.providerId
                }
              />
            </div>
          </div>
        )
      })}
      {quick.sheet}
      {!writable && <p>Enable writes on the server to add titles.</p>}
      <ProviderAlert error={error} retry={() => void search()} />
      {selected && (
        <CatalogPreview
          saves={video && writable ? saves : undefined}
          pager={pager}
          kind={kind}
          selected={selected}
          libraryId={libraryId}
          admin
          writable={writable}
          request={request}
          close={() => choose()}
          onAdded={onAdded}
        />
      )}
      {draft && writable && (
        <AddDialog
          request={request}
          kind={kind}
          draft={draft}
          onAdded={(title, id) => {
            setDraft(undefined)
            quickAdded({ ...draft, title }, id)
          }}
          close={() => setDraft(undefined)}
        />
      )}
      {manual && writable && (
        <AddDialog
          request={request}
          kind={kind}
          draft={{ title: term }}
          onAdded={onAdded}
          close={() => setManual(false)}
        />
      )}
    </>
  )
}

export function CatalogPreview({
  saves,
  kind,
  selected,
  pager,
  libraryId: known,
  admin,
  writable,
  request,
  close,
  onAdded,
}: {
  kind: Section
  selected: Match
  pager?: Pager
  saves?: ExploreSaves
  libraryId?: string
  admin: boolean
  writable: boolean
  request: Api
  close: () => void
  /** Administrators only: members request titles instead of adding them. */
  onAdded?: (title: string, id: string) => void
}) {
  const [action, setAction] = useState<'download' | 'add'>()
  const id = selected.providerId
  const saved = selected.saved || (id && saves?.isSaved(id))
  const saveError = saves?.mutation.variables?.providerId === id && saves?.mutation.error
  const video = kind === 'movies' || kind === 'tvshows'
  // Members see what the library and their own requests know about this title.
  const asking = !admin && !!id && isRequestSection(kind)
  const status = useLibraryStatus(request, kind, asking ? [id] : [])
  const entry = id && asking ? status.items[id] : undefined
  const ask = useQuickRequest(request, isRequestSection(kind) ? kind : 'movies')
  const current = ask.variables?.providerId === id
  const libraryId = known ?? entry?.libraryId ?? undefined
  const target = entry?.request ? statusTarget(kind, selected.title, entry) : undefined
  return (
    <>
      <Sheet
        title={labels[kind].slice(0, -1) + ' details'}
        close={close}
        pager={action ? undefined : pager}
      >
        <DetailHero
          key={pager?.index}
          status={
            entry && (
              <>
                <StatusBadge entry={entry} />
                <RequestBadge entry={entry} />
              </>
            )
          }
          notice={
            <>
              {saveError && <p role="alert">{saveError.message}</p>}
              {current && ask.error && <p role="alert">{ask.error.message}</p>}
              {current && ask.isSuccess && (
                <p role="status" className="request-sent">
                  <Check aria-hidden />
                  <span>
                    {kind === 'tvshows' ? 'All regular seasons requested.' : 'Requested.'} An
                    administrator will review it. <a href="#/requests">View your requests</a>
                  </span>
                </p>
              )}
            </>
          }
          section={kind}
          title={selected.title}
          image={selected.image}
          year={selected.year}
          subtitle={selected.creator}
          overview={selected.overview}
          genres={selected.genres}
          rating={selected.rating}
          request={request}
          tmdbId={video ? selected.providerId : undefined}
        >
          <div className="item-actions catalog-actions">
            {admin && (
              <button
                className="primary"
                title="Download options"
                aria-label="Download options"
                onClick={() => setAction('download')}
              >
                <Download />
                Download options
              </button>
            )}
            {asking && writable && canRequest(kind, entry) && !(current && ask.isSuccess) && (
              <StatusAction
                section={kind}
                title={selected.title}
                add={() => ask.mutate(selected)}
                busy={status.checking || (current && ask.isPending)}
                busyLabel={status.checking ? 'Checking…' : undefined}
                verb="Request"
              />
            )}
            {target && target.href !== '#/' + kind + '/' + libraryId && (
              <a className="status-action" href={target.href} aria-label={target.label}>
                <target.Icon aria-hidden />
                <span>{target.text}</span>
              </a>
            )}
            {libraryId ? (
              <a
                className="discover-source"
                title="Open in library"
                aria-label="Open in library"
                href={'#/' + kind + '/' + libraryId}
              >
                Open in library <Library />
              </a>
            ) : (
              admin &&
              writable && (
                <button
                  title="Add to library"
                  aria-label="Add to library"
                  onClick={() => setAction('add')}
                >
                  <Plus />
                  Add to library
                </button>
              )
            )}
            {saves && id && !libraryId && !entry?.request && (
              <button
                title={saved ? 'Saved to watchlist' : 'Save to watchlist'}
                aria-label={saved ? 'Saved to watchlist' : 'Save to watchlist'}
                aria-pressed={!!saved}
                aria-disabled={!!saved || saves.mutation.isPending}
                onClick={() => {
                  if (!saved && !saves.mutation.isPending)
                    saves.mutation.mutate({ ...selected, providerId: id })
                }}
              >
                {saved ? <BookmarkCheck /> : <Bookmark />}
                {saved ? 'Saved' : 'Save'}
              </button>
            )}
            {!admin && video && selected.providerId && (
              <a
                className="discover-source"
                target="_blank"
                rel="noreferrer"
                href={
                  'https://www.themoviedb.org/' +
                  (kind === 'movies' ? 'movie' : 'tv') +
                  '/' +
                  selected.providerId
                }
                aria-label="View on TMDB"
                title="View on TMDB"
              >
                TMDB <ArrowUpRight />
              </a>
            )}
            {!video && selected.providerId && <ProviderLink kind={kind} id={selected.providerId} />}
          </div>
        </DetailHero>
      </Sheet>
      {action === 'download' && (
        <ReleaseDialog
          request={request}
          writable={writable}
          image={selected.image}
          target={libraryId ? { section: kind, id: libraryId } : undefined}
          initialQuery={[selected.creator, selected.title, selected.year].filter(Boolean).join(' ')}
          close={() => setAction(undefined)}
        />
      )}
      {action === 'add' && writable && (
        <AddDialog
          request={request}
          kind={kind}
          draft={selected}
          onAdded={(title, added) => onAdded?.(title, added)}
          close={() => setAction(undefined)}
        />
      )}
    </>
  )
}

function ProviderLink({ kind, id }: { kind: Section; id: string }) {
  let href
  if (kind === 'artists' || kind === 'albums')
    href =
      'https://musicbrainz.org/' +
      (kind === 'artists' ? 'artist' : 'release-group') +
      '/' +
      encodeURIComponent(id)
  else if (/^\/(authors|works)\/OL\d+[WA]$/.test(id)) href = 'https://openlibrary.org' + id
  if (!href) return null
  return (
    <a
      className="discover-source"
      title={providers[media[kind]]}
      aria-label={providers[media[kind]]}
      href={href}
      target="_blank"
      rel="noreferrer"
    >
      {providers[media[kind]]} <ArrowUpRight />
    </a>
  )
}

function AddDialog({
  request,
  kind,
  draft,
  onAdded,
  close,
}: {
  request: Api
  kind: Section
  draft: Match
  onAdded: (title: string, id: string) => void
  close: () => void
}) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const leftover = useLeftover(request, 'add')
  const person = kind === 'authors' || kind === 'artists'
  const creator = kind === 'albums' ? 'Artist' : kind === 'books' ? 'Author' : null
  const parts =
    kind === 'albums' ? 'Track' : kind === 'tvshows' && !draft?.providerId ? 'Episode' : null
  async function save(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    if (busy) return
    const form = new FormData(e.currentTarget)
    const field = (key: string) => String(form.get(key) ?? '').trim()
    const title = draft.providerId ? draft.title : field('title')
    setBusy(true)
    setError('')
    try {
      const year = Number(field('year')) || undefined
      const video = kind === 'movies' ? 'movie' : kind === 'tvshows' ? 'tv' : undefined
      if (
        video &&
        !(await leftover.confirm({ kind: video, id: draft.providerId, title, year }))
      )
        return
      const { id } = await request<{ id: string }>('discovery', {
        providerId: draft.providerId,
        creatorId: draft.creatorId,
        // Simkl and JustWatch artwork is preview-only. Rust only accepts TMDB video covers.
        image:
          (kind === 'movies' || kind === 'tvshows') &&
          !isTmdbArtwork(draft.image)
            ? undefined
            : draft.image,
        overview: draft.overview,
        kind,
        title,
        year,
        creator: draft.creatorId && draft.creator ? draft.creator : field('creator') || undefined,
        rootFolderId: field('root'),
        qualityProfileId: field('profile') || undefined,
        fetchTracks: form.has('fetchTracks'),
        entries: field('entries')
          .split('\n')
          .map((t) => t.trim())
          .filter(Boolean),
        number: Number(field('number')) || undefined,
      })
      onAdded(title, id)
    } catch (err) {
      setError((err as Error).message)
    } finally {
      setBusy(false)
    }
  }

  const online = !!draft.providerId
  return (
    <LibraryDialog
      request={request}
      media={media[kind]}
      section={kind}
      draft={draft}
      busy={busy}
      error={error}
      close={close}
      save={save}
      needsCreator={!!creator && !draft.creator}
      fields={
        (!online || !person) && (
          <>
            {!online && (
              <label>
                {person ? 'Name' : 'Title'}
                <input name="title" defaultValue={draft.title} required maxLength={255} />
              </label>
            )}
            {creator && !(draft.creatorId && draft.creator) && (
              <label>
                {creator}
                <input name="creator" required maxLength={255} defaultValue={draft.creator ?? ''} />
              </label>
            )}
            {!person && (
              <label>
                Year (optional)
                <input
                  name="year"
                  type="number"
                  min={1000}
                  max={9999}
                  defaultValue={draft.year ?? ''}
                />
              </label>
            )}
          </>
        )
      }
    >
      {parts && (
        <details>
          <summary>
            {parts} list <ChevronDown />
          </summary>
          {kind === 'albums' && online && (
            <label className="discover-fetch">
              <input type="checkbox" name="fetchTracks" defaultChecked />
              Use MusicBrainz when the track list is empty
            </label>
          )}
          <label>
            {kind === 'albums' ? 'Disc' : 'Season'} number
            <input name="number" type="number" min={1} max={999} defaultValue={1} />
          </label>
          <label>
            {parts} titles, one per line
            <textarea name="entries" rows={4} />
          </label>
        </details>
      )}
      {leftover.sheet}
      {kind === 'tvshows' && online && <p>Importing episodes from TMDB can take up to a minute.</p>}
    </LibraryDialog>
  )
}
