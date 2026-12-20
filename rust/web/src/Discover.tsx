import { useEffect, useRef, useState, type FormEvent } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ArrowLeft, ChevronRight, Plus, Search } from 'lucide-react'
import type { Api } from './api'
import './discover.css'

type Props = { request: Api; writable: boolean; refresh: () => void }
type Choice = { id: string; name: string; mediaType: string | null }
type Match = {
  title: string
  year?: number
  creator?: string
  creatorId?: string
  image?: string
  overview?: string
  providerId?: string
}
const labels = {
  movies: 'Movies',
  tvshows: 'TV shows',
  albums: 'Albums',
  artists: 'Artists',
  books: 'Books',
  authors: 'Authors',
}
type Kind = keyof typeof labels
const media = {
  movies: 'movies',
  tvshows: 'tv',
  albums: 'music',
  artists: 'music',
  books: 'books',
  authors: 'books',
}
const providers = { movies: 'TMDB', tv: 'TMDB', music: 'MusicBrainz', books: 'Open Library' }

export default function Discover({ request, writable, refresh }: Props) {
  const [kind, setKind] = useState<Kind>('movies')
  const [term, setTerm] = useState('')
  const [hits, setHits] = useState<Match[]>()
  const [draft, setDraft] = useState<Match>()
  const [error, setError] = useState('')
  const [success, setSuccess] = useState('')
  const [busy, setBusy] = useState(false)
  const searchRef = useRef<AbortController | null>(null)
  useEffect(() => () => searchRef.current?.abort(), [])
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
  const provider = providers[media[kind] as keyof typeof providers]

  function choose(item?: Match) {
    setDraft(item)
    setError('')
    setSuccess('')
  }
  async function search(e: FormEvent) {
    e.preventDefault()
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
  async function save(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    if (!draft || !writable || busy) return
    const form = new FormData(e.currentTarget)
    const field = (key: string) => String(form.get(key) ?? '').trim()
    const title = field('title')
    setBusy(true)
    setError('')
    try {
      await request('discovery', {
        ...draft,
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
      choose()
      setSuccess(title + ' added to your library.')
      refresh()
    } catch (err) {
      setError((err as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <section className="discover">
      {!draft ? (
        <>
          <form onSubmit={search} className="discover-search">
            <select
              aria-label="Media type"
              value={kind}
              disabled={busy}
              onChange={(e) => {
                setKind(e.target.value as Kind)
                setHits(undefined)
                choose()
              }}
            >
              {(Object.keys(labels) as Kind[]).map((k) => (
                <option key={k} value={k}>
                  {labels[k]}
                </option>
              ))}
            </select>
            <input
              aria-label="Search catalog"
              placeholder={'Search ' + provider}
              maxLength={128}
              value={term}
              disabled={busy}
              onChange={(e) => {
                setTerm(e.target.value)
                setHits(undefined)
                choose()
              }}
            />
            <button className="primary" disabled={busy || !term.trim()}>
              <Search />
              {busy ? 'Searching…' : 'Search'}
            </button>
          </form>
          <div className="discover-top">
            <p aria-live="polite">
              {hits
                ? hits.length
                  ? hits.length + (hits.length === 1 ? ' match' : ' matches')
                  : 'No matches'
                : 'Search ' + labels[kind].toLowerCase() + ' on ' + provider + '.'}
            </p>
            <button onClick={() => choose({ title: term })} disabled={busy || !writable}>
              <Plus />
              Add manually
            </button>
          </div>
          {success && <p role="status">{success}</p>}
          {hits?.map((hit, i) => (
            <button
              className="discover-result"
              key={hit.providerId ?? i}
              onClick={() => choose(hit)}
            >
              {hit.image && (
                <img
                  alt=""
                  loading="lazy"
                  referrerPolicy="no-referrer"
                  src={hit.image}
                  onError={(e) => (e.currentTarget.hidden = true)}
                />
              )}
              <span>
                <strong>{hit.title}</strong>
                <small>{[hit.creator, hit.year].filter(Boolean).join(' · ')}</small>
                {hit.overview && <span>{hit.overview}</span>}
              </span>
              <ChevronRight />
            </button>
          ))}
        </>
      ) : (
        <>
          <button className="discover-back" onClick={() => choose()} disabled={busy}>
            <ArrowLeft />
            Back to search
          </button>
          <form onSubmit={save} className="discover-form">
            <h2>{draft.providerId ? 'Add to library' : 'Add manually'}</h2>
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
              !roots.length && <p>Add a compatible folder in Settings first.</p>
            )}
            <button className="primary" disabled={!writable || busy || !roots.length}>
              <Plus />
              {busy ? 'Adding…' : 'Add to library'}
            </button>
          </form>
        </>
      )}
      {!writable && <p>Enable writes on the server to add titles.</p>}
      {error && <p role="alert">{error}</p>}
    </section>
  )
}
