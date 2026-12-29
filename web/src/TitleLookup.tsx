import { useQuery } from '@tanstack/react-query'
import type { Api } from './api'
import type { Context } from './Tools'
import { CatalogCover } from './CatalogCover'
import { CatalogPreview, usePreviewSelection, type Match } from './Discover'
import {
  RequestBadge,
  StatusAction,
  StatusBadge,
  useLibraryStatus,
  useQuickRequest,
  type Candidate,
} from './LibraryStatus'
import { ProviderAlert } from './ProviderAlert'
import { canRequest, type Entry, type RequestSection } from './requestState'
import { StreamingBadges } from './StreamingBadges'
import { useExploreSaves } from './useExploreSaves'
import './discover.css'

const names = {
  movies: ['Movies', 'TMDB'],
  tvshows: ['TV shows', 'TMDB'],
  albums: ['Albums', 'MusicBrainz'],
  books: ['Books', 'Open Library'],
} as const

/** Titles the library may not have yet, each with its state or a Request button. */
export function TitleLookup({
  context,
  kinds,
  kind,
  term,
  submitted,
  href,
  onRequested,
}: {
  context: Context
  kinds: RequestSection[]
  kind: RequestSection
  term: string
  submitted: string
  href: (kind: RequestSection) => string
  onRequested: (item: Candidate) => void
}) {
  const { request, user, writable } = context
  const { selected, choose, pager } = usePreviewSelection()
  const video = kind === 'movies' || kind === 'tvshows'
  const saves = useExploreSaves(request, user.id, kind === 'movies' ? 'movie' : 'tv')
  const search = useQuery({
    queryKey: ['title-lookup', kind, submitted],
    enabled: !!submitted,
    staleTime: 5 * 60_000,
    refetchOnWindowFocus: false,
    queryFn: ({ signal }) =>
      request<Match[]>(
        'discovery/search?kind=' + kind + '&q=' + encodeURIComponent(submitted),
        undefined,
        signal
      ),
  })
  const hits = submitted ? search.data : undefined
  const status = useLibraryStatus(request, kind, hits?.map((hit) => hit.providerId) ?? [])
  const [name, provider] = names[kind]
  return (
    <section className="discover title-lookup" aria-labelledby="title-lookup">
      <h2 id="title-lookup">Beyond your library</h2>
      <nav className="section-tabs" aria-label="Look for">
        {kinds.map((option) => (
          <a
            key={option}
            href={href(option)}
            aria-current={submitted && option === kind ? 'page' : undefined}
          >
            {names[option][0]}
          </a>
        ))}
      </nav>
      {!submitted ? (
        <p>
          {writable ? 'Find “' + term + '” and request it.' : 'Look up “' + term + '”.'} Choose a
          type or press Enter.
        </p>
      ) : (
        <p role="status">
          {search.isFetching
            ? 'Searching ' + provider + '…'
            : hits
              ? hits.length
                ? hits.length + (hits.length === 1 ? ' match' : ' matches') + ' on ' + provider
                : 'No ' + name.replace(/^[MAB]/, (c) => c.toLowerCase()) + ' found. Try fewer words.'
              : ''}
        </p>
      )}
      {submitted && !search.isFetching && (
        <ProviderAlert error={search.error} retry={() => void search.refetch()} />
      )}
      {!writable && !!hits?.length && <p>This server is read-only, so requests are off.</p>}
      {hits?.map((hit, index) => (
        <LookupResult
          key={kind + (hit.providerId ?? index)}
          request={request}
          section={kind}
          hit={hit}
          entry={hit.providerId ? status.items[hit.providerId] : undefined}
          checking={status.checking}
          writable={writable}
          open={() => choose(hits, index)}
          onRequested={onRequested}
        />
      ))}
      {selected && (
        <CatalogPreview
          saves={video && writable ? saves : undefined}
          pager={pager}
          kind={kind}
          selected={selected}
          admin={false}
          writable={writable}
          request={request}
          close={() => choose()}
        />
      )}
    </section>
  )
}

/** Each row owns its request, so asking for two titles at once keeps both states apart. */
function LookupResult({
  request,
  section,
  hit,
  entry,
  checking,
  writable,
  open,
  onRequested,
}: {
  request: Api
  section: RequestSection
  hit: Match
  entry?: Entry
  checking: boolean
  writable: boolean
  open: () => void
  onRequested: (item: Candidate) => void
}) {
  const ask = useQuickRequest(request, section, undefined, onRequested)
  const video = section === 'movies' || section === 'tvshows'
  const requestable = writable && !!hit.providerId && canRequest(section, entry) && !ask.isSuccess
  return (
    <div className="discover-result">
      <button className="discover-open" aria-haspopup="dialog" onClick={open}>
        <CatalogCover section={section} src={hit.image} />
        <span className="discover-caption">
          <strong>{hit.title}</strong>
          <small>{[hit.creator, hit.year].filter(Boolean).join(' · ')}</small>
          {hit.overview && <span className="discover-summary">{hit.overview}</span>}
          {video && hit.providerId && (
            <StreamingBadges
              request={request}
              kind={section === 'movies' ? 'movie' : 'tv'}
              id={hit.providerId}
              title={hit.title}
            />
          )}
        </span>
      </button>
      <div className="discover-state">
        <StatusBadge entry={entry} />
        <RequestBadge entry={entry} />
        <StatusAction section={section} title={hit.title} entry={entry} />
        {requestable && (
          <StatusAction
            section={section}
            title={hit.title}
            add={() => ask.mutate(hit)}
            busy={checking || ask.isPending}
            busyLabel={checking ? 'Checking…' : undefined}
            verb="Request"
          />
        )}
      </div>
      {ask.error && <p role="alert">{ask.error.message}</p>}
    </div>
  )
}
