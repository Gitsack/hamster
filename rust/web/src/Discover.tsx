import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  Bookmark,
  BookmarkCheck,
  Download,
  X,
  ArrowUpRight,
  BookOpen,
  Check,
  ChevronRight,
  Film,
  Globe,
  Music2,
  Library,
  Plus,
  Search,
  Tv,
} from 'lucide-react'
import type { Api } from './api'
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
import './discover.css'

type Props = {
  userId: string
  request: Api
  writable: boolean
  refresh: () => void
  enabled?: Section[]
}
type Choice = { id: string; name: string; mediaType: string | null }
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
        <p role="alert">{tracks.error.message}</p>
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
                ? 'https://coverartarchive.org/release-group/' +
                  encodeURIComponent(selected.albumMusicbrainzId) +
                  '/front-500'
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
  const [added, setAdded] = useState<Record<string, string>>({})
  const [hits, setHits] = useState<Match[]>()
  const [error, setError] = useState('')
  const [success, setSuccess] = useState<{ title: string; id: string }>()
  const searchRef = useRef<AbortController | null>(null)
  useEffect(() => () => searchRef.current?.abort(), [])
  const provider = providers[media[kind]]
  const video = kind === 'movies' || kind === 'tvshows'

  function choose(items?: Match[], index?: number) {
    preview(items, index)
    setManual(false)
    setError('')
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
      if (!abort.signal.aborted) setError((err as Error).message)
    } finally {
      setBusy(false)
    }
  }
  useEffect(() => {
    if (new URLSearchParams(location.hash.split('?')[1]).get('lookup') === '1' && term)
      void search()
  }, [])
  const libraryId =
    selected && (selected.libraryId || (selected.providerId && added[selected.providerId]))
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
          request={request}
          kind={kind}
          choose={choose}
          added={added}
          writable={writable}
        />
      )}
      {hits?.map((hit, i) => (
        <button
          className="discover-result"
          key={hit.providerId ?? i}
          onClick={() => choose(hits, i)}
        >
          <CatalogCover section={kind} src={hit.image} />
          <span className="discover-caption">
            <strong>{hit.title}</strong>
            <small>
              {[hit.creator, hit.year, hit.providerId && added[hit.providerId] && 'In library']
                .filter(Boolean)
                .join(' · ')}
            </small>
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
          <ChevronRight />
        </button>
      ))}
      {!writable && <p>Enable writes on the server to add titles.</p>}
      {error && <p role="alert">{error}</p>}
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
  libraryId,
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
  onAdded: (title: string, id: string) => void
}) {
  const [action, setAction] = useState<'download' | 'add'>()
  const id = selected.providerId
  const saved = selected.saved || (id && saves?.isSaved(id))
  const saveError = saves?.mutation.variables?.providerId === id && saves?.mutation.error
  const video = kind === 'movies' || kind === 'tvshows'
  return (
    <>
      <Sheet
        title={labels[kind].slice(0, -1) + ' details'}
        close={close}
        pager={action ? undefined : pager}
      >
        <DetailHero
          key={pager?.index}
          notice={saveError && <p role="alert">{saveError.message}</p>}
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
            {saves && id && !libraryId && (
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
          onAdded={onAdded}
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
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  const options = useQuery({
    queryKey: ['discovery-options'],
    queryFn: ({ signal }) =>
      Promise.all(
        ['rootfolders', 'qualityprofiles'].map((path) => request<Choice[]>(path, undefined, signal))
      ),
    staleTime: 0,
  })
  const [roots = [], profiles = []] = (options.data ?? []).map((rows) =>
    rows.filter((r) => !r.mediaType || r.mediaType === media[kind])
  )
  const person = kind === 'authors' || kind === 'artists'
  const creator = kind === 'albums' ? 'Artist' : kind === 'books' ? 'Author' : null
  const parts =
    kind === 'albums' ? 'Track' : kind === 'tvshows' && !draft?.providerId ? 'Episode' : null
  async function save(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    if (busy) return
    const form = new FormData(e.currentTarget)
    const field = (key: string) => String(form.get(key) ?? '').trim()
    const title = field('title')
    setBusy(true)
    setError('')
    try {
      const { id } = await request<{ id: string }>('discovery', {
        providerId: draft.providerId,
        creatorId: draft.creatorId,
        // Simkl and JustWatch artwork is preview-only. Rust only accepts TMDB video covers.
        image:
          (kind === 'movies' || kind === 'tvshows') &&
          !draft.image?.startsWith('https://image.tmdb.org/')
            ? undefined
            : draft.image,
        overview: draft.overview,
        kind,
        title,
        year: Number(field('year')) || undefined,
        creator: field('creator') || undefined,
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
  return (
    <dialog
      ref={ref}
      className="discover-add"
      aria-labelledby="discover-add-title"
      onCancel={(e) => {
        e.preventDefault()
        if (!busy) close()
      }}
    >
      <form onSubmit={save} className="discover-form">
        <div className="discover-form-head">
          <h2 id="discover-add-title">{draft.providerId ? 'Add to library' : 'Add manually'}</h2>
          <button
            type="button"
            className="icon"
            aria-label="Close library options"
            onClick={close}
            disabled={busy}
          >
            <X />
          </button>
        </div>
        <label>
          {person ? 'Name' : 'Title'}
          <input
            name="title"
            defaultValue={draft.title}
            required
            maxLength={255}
            readOnly={!!draft.providerId}
          />
        </label>
        {creator && (
          <label>
            {creator}
            <input
              name="creator"
              required
              maxLength={255}
              defaultValue={draft.creator ?? ''}
              readOnly={!!draft.creatorId}
            />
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
        {kind === 'albums' && draft.providerId && (
          <label className="discover-fetch">
            <input type="checkbox" name="fetchTracks" defaultChecked />
            Fetch track titles from MusicBrainz unless I enter my own
          </label>
        )}
        {parts && (
          <>
            <label>
              {kind === 'albums' ? 'Disc' : 'Season'} number
              <input name="number" type="number" min={1} max={999} defaultValue={1} />
            </label>
            <label>
              {parts} titles (optional, one per line)
              <textarea name="entries" rows={4} />
            </label>
          </>
        )}
        {kind === 'tvshows' && draft.providerId && (
          <p>Seasons and episodes will be imported from TMDB. This can take up to a minute.</p>
        )}
        <label>
          Library folder
          <select required name="root">
            {roots.map((r) => (
              <option key={r.id} value={r.id}>
                {r.name}
              </option>
            ))}
          </select>
        </label>
        <label>
          Quality profile
          <select name="profile">
            <option value="">None</option>
            {profiles.map((r) => (
              <option key={r.id} value={r.id}>
                {r.name}
              </option>
            ))}
          </select>
        </label>
        {options.error ? (
          <p role="alert">{options.error.message}</p>
        ) : (
          !options.isLoading &&
          !roots.length && (
            <p>
              Add a compatible folder in <a href="#/tools/media">Settings</a> first.
            </p>
          )
        )}

        {error && <p role="alert">{error}</p>}
        <div className="discover-form-actions">
          <button type="button" disabled={busy} onClick={close}>
            Cancel
          </button>
          <button className="primary" disabled={busy || !roots.length || !!options.error}>
            <Plus />
            {busy ? 'Adding…' : 'Add to library'}
          </button>
        </div>
      </form>
    </dialog>
  )
}
