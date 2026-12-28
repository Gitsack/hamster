import { useEffect, useRef, useState, type FormEvent } from 'react'
import { ArrowUpRight, Check, ChevronRight, Plus, Search } from 'lucide-react'
import type { Api } from './api'
import { ProviderAlert } from './ProviderAlert'
import { LibraryDialog } from './LibraryDialog'
import type { Section } from './types'
import { CatalogCover } from './CatalogCover'

export type EditionKind = 'comic' | 'manga' | 'magazine' | 'audiobook' | 'musicvideo'
export type Edition = {
  title: string
  providerId?: string
  creator?: string | null
  year?: number | null
  image?: string | null
  overview?: string | null
  narrator?: string | null
  durationMinutes?: number | null
  issues?: number | null
}
type Config = {
  provider: string
  search: string
  section: Section
  media: 'books' | 'movies'
  creator?: string
  issues?: string
  hint: string
}
const configs: Record<EditionKind, Config> = {
  comic: {
    provider: 'ComicVine',
    search: 'Search comic series',
    section: 'authors',
    media: 'books',
    issues: '1-12, 15',
    hint: 'Searching ComicVine needs a free API key in Settings → Media → Libraries. You can also add a series by hand.',
  },
  manga: {
    provider: 'MangaDex',
    search: 'Search manga',
    section: 'authors',
    media: 'books',
    issues: '1-12 for volumes, c1100 for chapters',
    hint: 'Search MangaDex for a series and its volumes.',
  },
  magazine: {
    provider: '',
    search: '',
    section: 'authors',
    media: 'books',
    issues: '2026-12, 2026-12-24 or 52/2026',
    hint: 'Magazines have no online catalog. Add one by its name in release titles, then find its issues on your indexers.',
  },
  audiobook: {
    provider: 'Audible',
    search: 'Search audiobooks',
    section: 'books',
    media: 'books',
    creator: 'Author',
    hint: 'Search Audible by title, author or narrator.',
  },
  musicvideo: {
    provider: 'MusicBrainz',
    search: 'Search artist and song',
    section: 'movies',
    media: 'movies',
    creator: 'Artist',
    hint: 'Search MusicBrainz by artist and song.',
  },
}

function region() {
  const [language, country] = navigator.language.toLowerCase().split('-')
  const code = country ?? language
  return { gb: 'uk', at: 'de', ch: 'de', ja: 'jp' }[code] ?? code
}
export function length(minutes?: number | null) {
  if (!minutes) return ''
  return [
    Math.floor(minutes / 60) && Math.floor(minutes / 60) + 'h',
    minutes % 60 && (minutes % 60) + 'm',
  ]
    .filter(Boolean)
    .join(' ')
}

export default function EditionCatalog({
  request,
  writable,
  refresh,
  kind,
  term,
  setTerm,
  busy,
  setBusy,
}: {
  request: Api
  writable: boolean
  refresh: () => void
  kind: EditionKind
  term: string
  setTerm: (term: string) => void
  busy: boolean
  setBusy: (busy: boolean) => void
}) {
  const config = configs[kind]
  const [hits, setHits] = useState<Edition[]>()
  const [draft, setDraft] = useState<Edition>()
  const [error, setError] = useState<unknown>()
  const [added, setAdded] = useState<Record<string, string>>({})
  const [success, setSuccess] = useState<{ title: string; id: string }>()
  const pending = useRef<AbortController | null>(null)
  useEffect(() => () => pending.current?.abort(), [])
  async function search(event?: FormEvent) {
    event?.preventDefault()
    if (!term.trim() || busy) return
    const abort = new AbortController()
    pending.current = abort
    setBusy(true)
    setError(undefined)
    setSuccess(undefined)
    setHits(undefined)
    try {
      const query = new URLSearchParams({ kind, q: term.trim(), region: region() })
      setHits(await request<Edition[]>('editions/search?' + query, undefined, abort.signal))
    } catch (err) {
      if (!abort.signal.aborted) setError(err)
    } finally {
      setBusy(false)
    }
  }
  const manual = (
    <button
      className={config.provider ? 'manual-add' : 'primary'}
      type="button"
      aria-label="Add manually"
      title="Add manually"
      disabled={busy || !writable}
      onClick={() => setDraft({ title: term })}
    >
      <Plus />
      <span>{config.provider ? 'Add manually' : 'Add magazine'}</span>
    </button>
  )
  return (
    <>
      {config.provider ? (
        <form onSubmit={search} className="discover-search">
          <input
            type="search"
            aria-label={config.search}
            placeholder={config.search}
            maxLength={128}
            value={term}
            disabled={busy}
            onChange={(e) => {
              setTerm(e.target.value)
              setHits(undefined)
            }}
          />
          <button aria-label="Search" className="primary" disabled={busy || !term.trim()}>
            <Search />
            <span>{busy ? 'Searching…' : 'Search'}</span>
          </button>
          {manual}
        </form>
      ) : (
        manual
      )}
      <div className="discover-top">
        <p aria-live="polite">
          {hits
            ? hits.length
              ? hits.length + (hits.length === 1 ? ' match' : ' matches')
              : 'No matches. Try fewer words.'
            : busy
              ? 'Searching ' + config.provider + '…'
              : config.hint}
        </p>
      </div>
      {success && (
        <p role="status">
          <Check /> {success.title} added.{' '}
          <a href={'#/' + config.section + '/' + success.id}>
            Open <ArrowUpRight />
          </a>
        </p>
      )}
      {hits?.map((hit) => {
        const id = hit.providerId && added[hit.providerId]
        const content = (
          <>
            <CatalogCover
              section={config.section === 'authors' ? 'books' : config.section}
              src={hit.image}
            />
            <span className="discover-caption">
              <strong>{hit.title}</strong>
              <small>
                {[
                  hit.creator,
                  hit.narrator && 'Read by ' + hit.narrator,
                  hit.year,
                  length(hit.durationMinutes),
                  hit.issues && hit.issues + (kind === 'manga' ? ' volumes' : ' issues'),
                  id && 'In library',
                ]
                  .filter(Boolean)
                  .join(' · ')}
              </small>
              {hit.overview && <span className="discover-summary">{hit.overview}</span>}
            </span>
            {id ? <ArrowUpRight /> : <ChevronRight />}
          </>
        )
        return id ? (
          <a
            className="discover-result"
            key={hit.providerId}
            href={'#/' + config.section + '/' + id}
          >
            {content}
          </a>
        ) : (
          <button
            className="discover-result"
            key={hit.providerId}
            disabled={!writable}
            onClick={() => setDraft(hit)}
          >
            {content}
          </button>
        )
      })}
      {!writable && <p>Enable writes on the server to add titles.</p>}
      <ProviderAlert error={error} retry={() => void search()} />
      {draft && writable && (
        <AddEdition
          request={request}
          kind={kind}
          draft={draft}
          close={() => setDraft(undefined)}
          onAdded={(title, id) => {
            if (draft.providerId) setAdded((all) => ({ ...all, [draft.providerId!]: id }))
            setDraft(undefined)
            setSuccess({ title, id })
            refresh()
          }}
        />
      )}
    </>
  )
}

function AddEdition({
  request,
  kind,
  draft,
  close,
  onAdded,
}: {
  request: Api
  kind: EditionKind
  draft: Edition
  close: () => void
  onAdded: (title: string, id: string) => void
}) {
  const config = configs[kind]
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const online = !!draft.providerId
  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const form = new FormData(event.currentTarget)
    const field = (key: string) => String(form.get(key) ?? '').trim()
    const title = field('title')
    const year = Number(field('year')) || undefined
    const shared = {
      title,
      image: draft.image ?? undefined,
      rootFolderId: field('root'),
      qualityProfileId: field('profile') || undefined,
    }
    setBusy(true)
    setError('')
    try {
      const { id } =
        kind === 'audiobook'
          ? await request<{ id: string }>('editions/audiobooks', {
              ...shared,
              author: field('creator'),
              narrator: field('narrator') || undefined,
              overview: draft.overview ?? undefined,
              durationMinutes: draft.durationMinutes ?? undefined,
              year,
            })
          : kind === 'musicvideo'
            ? await request<{ id: string }>('editions/music-videos', {
                ...shared,
                artist: field('creator'),
                providerId: draft.providerId,
                runtime: draft.durationMinutes ?? undefined,
                year,
              })
            : await request<{ id: string }>('editions/series', {
                ...shared,
                kind,
                overview: draft.overview ?? undefined,
                providerId: draft.providerId,
                issues: field('issues'),
                requested: form.has('requested'),
              })
      onAdded(title, id)
    } catch (err) {
      setError((err as Error).message)
      setBusy(false)
    }
  }
  return (
    <LibraryDialog
      request={request}
      media={config.media}
      section={config.media}
      draft={draft}
      busy={busy}
      error={error}
      close={close}
      save={save}
      needsCreator={!!config.creator && !draft.creator}
      fields={
        <>
          <label>
            {config.issues ? 'Series title' : 'Title'}
            <input name="title" defaultValue={draft.title} required maxLength={255} />
            {config.issues && (
              <small>Use the name found in release titles. Hamster matches downloads by it.</small>
            )}
          </label>
          {config.creator && (
            <label>
              {config.creator}
              <input name="creator" required maxLength={255} defaultValue={draft.creator ?? ''} />
            </label>
          )}
          {kind === 'audiobook' && (
            <label>
              Narrator (optional)
              <input name="narrator" maxLength={255} defaultValue={draft.narrator ?? ''} />
            </label>
          )}
          {config.creator && (
            <label>
              Year (optional)
              <input
                name="year"
                type="number"
                min={kind === 'musicvideo' ? 1870 : 1000}
                max={9999}
                defaultValue={draft.year ?? ''}
              />
            </label>
          )}
        </>
      }
    >
      {config.issues && (
        <>
          {online ? (
            <p>
              Known {kind === 'manga' ? 'volumes' : 'issues'} are added from {config.provider}.
              Following the series adds and requests new ones.
            </p>
          ) : (
            <label>
              {kind === 'manga' ? 'Volumes' : 'Issues'} (optional)
              <input name="issues" placeholder={config.issues} autoComplete="off" />
            </label>
          )}
          <label className="discover-fetch">
            <input type="checkbox" name="requested" />
            Request all {kind === 'manga' ? 'volumes' : 'issues'} for download
          </label>
        </>
      )}
    </LibraryDialog>
  )
}
