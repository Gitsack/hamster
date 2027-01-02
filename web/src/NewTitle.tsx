import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Check, Search } from 'lucide-react'
import type { Api } from './api'
import { CatalogCover } from './CatalogCover'
import type { Match } from './Discover'
import { fileTitle } from './fileTitle'
import { StatusBadge, useLibraryStatus } from './LibraryStatus'
import { ProviderAlert } from './ProviderAlert'

/** File kinds whose title can be added together with the file. */
export const newTitleKinds = {
  movie: { section: 'movies', media: 'movies', one: 'movie', provider: 'TMDB' },
  book: { section: 'books', media: 'books', one: 'book', provider: 'Open Library' },
  track: { section: 'albums', media: 'music', one: 'album', provider: 'MusicBrainz' },
} as const
export type NewTitleKind = keyof typeof newTitleKinds
export function canAddTitle(kind: string): kind is NewTitleKind {
  return Object.hasOwn(newTitleKinds, kind)
}

/** What POST /imports/new-title/preview needs besides the file. */
export type NewTitleChoice = {
  title: string
  year?: number
  creator?: string
  creatorId?: string
  providerId?: string
  image?: string
  overview?: string
  rootId: string
}

const key = (hit: Match) => hit.providerId ?? hit.title + hit.year

/** Find a title the library lacks. Choosing one changes nothing until the link is confirmed. */
export function NewTitle({
  request,
  kind,
  source,
  rootId,
  onChange,
  onExisting,
}: {
  request: Api
  kind: NewTitleKind
  source: string
  /** Set when the file came from a known library folder. */
  rootId?: string
  onChange: (choice?: NewTitleChoice) => void
  /** The title is already here, so its entry should be picked instead. */
  onExisting: (title: string) => void
}) {
  const { section, media, one, provider } = newTitleKinds[kind]
  const [term, setTerm] = useState(() => (source ? fileTitle(source, kind) : ''))
  const [submitted, setSubmitted] = useState(term)
  const [picked, setPicked] = useState<Match>()
  const [root, setRoot] = useState(rootId ?? '')
  const [manual, setManual] = useState(false)
  const [own, setOwn] = useState({ title: term, year: '', creator: '' })
  const roots = useQuery({
    queryKey: ['imports', 'roots'],
    enabled: !rootId,
    queryFn: ({ signal }) =>
      request<{ id: string; name: string; media: string | null }[]>(
        'imports/roots',
        undefined,
        signal
      ),
  })
  const folders = roots.data?.filter((row) => !row.media || row.media === media) ?? []
  const search = useQuery({
    queryKey: ['title-lookup', section, submitted],
    enabled: !!submitted && !manual,
    staleTime: 5 * 60_000,
    refetchOnWindowFocus: false,
    queryFn: ({ signal }) =>
      request<Match[]>(
        'discovery/search?kind=' + section + '&q=' + encodeURIComponent(submitted),
        undefined,
        signal
      ),
  })
  const hits = submitted ? search.data : undefined
  const status = useLibraryStatus(request, section, hits?.map((hit) => hit.providerId) ?? [])

  function report(match: Match | undefined, folder: string) {
    onChange(
      match && folder
        ? {
            title: match.title,
            year: match.year,
            creator: match.creator || undefined,
            creatorId: match.creatorId,
            providerId: match.providerId,
            // The server only accepts TMDB covers for movies.
            image:
              section === 'movies' && !match.image?.startsWith('https://image.tmdb.org/')
                ? undefined
                : match.image,
            overview: match.overview,
            rootId: folder,
          }
        : undefined
    )
  }
  function pick(match?: Match) {
    setPicked(match)
    report(match, root)
  }
  function type(change: Partial<typeof own>) {
    const next = { ...own, ...change }
    setOwn(next)
    const year = next.year.trim()
    const complete =
      next.title.trim() && (!year || /^\d{4}$/.test(year)) && (kind !== 'book' || next.creator.trim())
    pick(
      complete
        ? {
            title: next.title.trim(),
            year: year ? Number(year) : undefined,
            creator: next.creator.trim() || undefined,
          }
        : undefined
    )
  }
  function find() {
    pick()
    setSubmitted(term.trim())
  }

  return (
    <div className="new-title">
      {!rootId && (
        <label>
          Library folder that holds the file
          <select
            aria-label="Library folder"
            required
            value={root}
            onChange={(e) => {
              setRoot(e.target.value)
              report(picked, e.target.value)
            }}
          >
            <option value="" disabled>
              {roots.isPending
                ? 'Loading folders…'
                : folders.length
                  ? 'Choose a folder…'
                  : 'No folder for this media type'}
            </option>
            {folders.map((row) => (
              <option key={row.id} value={row.id}>
                {row.name}
              </option>
            ))}
          </select>
        </label>
      )}
      {roots.error && <p role="alert">{roots.error.message}</p>}
      {manual ? (
        <div className="new-title-manual">
          <label>
            Title
            <input
              required
              maxLength={255}
              value={own.title}
              onChange={(e) => type({ title: e.target.value })}
            />
          </label>
          {kind === 'book' && (
            <label>
              Author
              <input
                required
                maxLength={255}
                value={own.creator}
                onChange={(e) => type({ creator: e.target.value })}
              />
            </label>
          )}
          <label>
            Year (optional)
            <input
              inputMode="numeric"
              pattern="\d{4}"
              maxLength={4}
              value={own.year}
              onChange={(e) => type({ year: e.target.value })}
            />
          </label>
        </div>
      ) : (
        <>
          <div className="new-title-search">
            <input
              type="search"
              aria-label={'Search ' + provider}
              placeholder={'Find the ' + one + '…'}
              value={term}
              onChange={(e) => setTerm(e.target.value)}
              onKeyDown={(e) => {
                if (e.key !== 'Enter') return
                // Enter belongs to this search, not to the import form around it.
                e.preventDefault()
                if (term.trim()) find()
              }}
            />
            <button type="button" disabled={!term.trim()} onClick={find}>
              <Search aria-hidden />
              Search
            </button>
          </div>
          {submitted && (search.isFetching || hits) && (
            <small aria-live="polite">
              {search.isFetching
                ? 'Searching ' + provider + '…'
                : hits?.length
                  ? hits.length + (hits.length === 1 ? ' match' : ' matches') + ' on ' + provider
                  : 'No match on ' + provider + '. Try fewer words.'}
            </small>
          )}
          {!search.isFetching && (
            <ProviderAlert error={search.error} retry={() => void search.refetch()} />
          )}
          {!!hits?.length && (
            <div className="new-title-hits" role="group" aria-label={'Matches on ' + provider}>
              {hits.map((hit) => {
                const entry = hit.providerId ? status.items[hit.providerId] : undefined
                const chosen = !!picked && key(picked) === key(hit)
                const label = [hit.title, hit.creator, hit.year].filter(Boolean).join(', ')
                return entry ? (
                  <div className="new-title-hit" key={key(hit)}>
                    <Face section={section} hit={hit} />
                    <span className="new-title-state">
                      <StatusBadge entry={entry} />
                      <button
                        type="button"
                        aria-label={'Use the library entry for ' + hit.title}
                        onClick={() => onExisting(hit.title)}
                      >
                        Use entry
                      </button>
                    </span>
                  </div>
                ) : (
                  <button
                    type="button"
                    className="new-title-hit"
                    key={key(hit)}
                    aria-pressed={chosen}
                    aria-label={label}
                    disabled={status.checking}
                    onClick={() => pick(chosen ? undefined : hit)}
                  >
                    <Face section={section} hit={hit} />
                    {chosen && <Check aria-hidden />}
                  </button>
                )
              })}
            </div>
          )}
        </>
      )}
      {kind !== 'track' && (
        <button
          type="button"
          className="new-title-switch"
          onClick={() => {
            pick()
            setManual(!manual)
            if (!manual) type({ title: own.title || term })
          }}
        >
          {manual ? 'Search ' + provider + ' instead' : 'Not listed? Enter the details yourself'}
        </button>
      )}
    </div>
  )
}

function Face({ section, hit }: { section: 'movies' | 'books' | 'albums'; hit: Match }) {
  return (
    <>
      <CatalogCover section={section} src={hit.image} />
      <span className="new-title-name">
        <strong>{hit.title}</strong>
        <small>{[hit.creator, hit.year].filter(Boolean).join(' · ')}</small>
      </span>
    </>
  )
}
