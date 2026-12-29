import { useDeferredValue, useEffect, useState } from 'react'
import { Check, Search, X } from 'lucide-react'
import { useQueries } from '@tanstack/react-query'
import type { Context } from './Tools'
import { asItem, type RecordData } from './catalog'
import { StreamingBadges } from './StreamingBadges'
import { CatalogCover } from './CatalogCover'
import Explore from './Explore'
import { useExploreSaves } from './useExploreSaves'
import { CatalogPreview, usePreviewSelection } from './Discover'
import { Availability } from './Availability'
import { TitleLookup } from './TitleLookup'
import { isRequestSection } from './requestState'

const shown = 6

// Members search the library as they type, then look beyond it for something to request.
// Adding titles and searching indexers stay with administrators.
export default function LibrarySearch({ context }: { context: Context }) {
  const [path, search] = location.hash.split('?')
  const params = new URLSearchParams(search)
  const linked = params.get('q')?.slice(0, 128) ?? ''
  const [query, setQuery] = useState(linked)
  const [followed, follow] = useState(linked)
  const [all, showAll] = useState(false)
  const [notice, setNotice] = useState<{ title: string; error?: string }>()
  // A confirmation repeats what the row now says. An error stays until it is read.
  useEffect(() => {
    if (!notice || notice.error) return
    const timer = setTimeout(() => setNotice(undefined), 8000)
    return () => clearTimeout(timer)
  }, [notice])
  // Back, header search and the navigation change the address while this page stays open.
  if (followed !== linked) {
    follow(linked)
    setQuery(linked)
    showAll(false)
  }
  const term = useDeferredValue(query.trim().toLowerCase())
  const { request, user, enabled } = context
  const videos = (['movies', 'tvshows'] as const).filter((kind) => enabled.includes(kind))
  const kind = videos.find((key) => path.endsWith('/' + key)) ?? videos[0]
  const kinds = enabled.filter(isRequestSection)
  const lookup = kinds.find((key) => path.endsWith('/' + key)) ?? kinds[0]
  const typed = query.trim()
  const lookupHref = (section: string) =>
    '#/tools/discover/' + section + '?lookup=1&q=' + encodeURIComponent(typed)
  const { selected, choose, pager } = usePreviewSelection()
  const saves = useExploreSaves(request, user.id, kind === 'movies' ? 'movie' : 'tv')
  const results = useQueries({
    queries: enabled.map((section) => ({
      queryKey: ['library', user.id, section],
      enabled: !!term,
      queryFn: async ({ signal }: { signal: AbortSignal }) => {
        const rows = await request<RecordData[]>(
          section === 'books' ? 'books?library=1' : section,
          undefined,
          signal
        )
        return rows.map((row) => asItem(section, row))
      },
    })),
  })
  const matches = term
    ? results.flatMap((group, i) =>
        (group.data ?? [])
          .filter((row) =>
            [row.title, row.year, row.subtitle, ...row.genres]
              .join(' ')
              .toLowerCase()
              .includes(term)
          )
          .map((item) => ({ section: enabled[i], item }))
      )
    : []
  return (
    <>
      <section className="library-search">
        <h1>Search</h1>
        <form
          className="discover-search"
          onSubmit={(event) => {
            event.preventDefault()
            if (typed && lookup) location.hash = lookupHref(lookup)
          }}
        >
          <input
            type="search"
            aria-label="Search titles"
            placeholder="Title, artist, genre or year"
            maxLength={128}
            value={query}
            onChange={(event) => {
              setQuery(event.target.value)
              showAll(false)
            }}
          />
          <button className="primary" aria-label="Search" disabled={!typed || !lookup}>
            <Search />
            <span>Search</span>
          </button>
        </form>
        {term && <h2>In your library</h2>}
        {term && results.some((r) => r.isError) && (
          <p role="alert">Some collections are unavailable.</p>
        )}
        {term && !matches.length && (
          <p role="status">
            {results.some((r) => r.isPending) ? 'Searching…' : 'Not in your library.'}
          </p>
        )}
        {matches.slice(0, all ? 100 : shown).map(({ item, section }) => (
          <a key={section + item.id} href={'#/' + section + '/' + item.id}>
            <CatalogCover section={section} src={item.posterUrl} />
            <span>
              {item.title}
              <small>{[item.subtitle, item.year].filter(Boolean).join(' · ')}</small>
            </span>
            {item.tmdbId && (
              <StreamingBadges
                request={request}
                kind={section === 'movies' ? 'movie' : 'tv'}
                title={item.title}
                id={String(item.tmdbId)}
              />
            )}
            {section !== 'artists' && section !== 'authors' && <Availability movie={item} />}
          </a>
        ))}
        {!all && matches.length > shown && (
          <button onClick={() => showAll(true)}>
            Show {matches.length > 100 ? 'more' : 'all ' + matches.length} library matches
          </button>
        )}
        {all && matches.length > 100 && (
          <p>Showing the first 100 matches. Narrow your search to see more.</p>
        )}
      </section>
      {typed && lookup && (
        <TitleLookup
          context={context}
          kinds={kinds}
          kind={lookup}
          // Editing the text waits for the next search instead of asking a provider per key.
          submitted={params.get('lookup') === '1' && typed === linked.trim() ? typed : ''}
          term={typed}
          href={lookupHref}
          onRequested={(item) => setNotice({ title: item.title })}
        />
      )}
      {!typed && !kind && !!kinds.length && <p>Search for an album or book to request it.</p>}
      {!typed && kind && (
        <section className="discover">
          <h2 className="member-explore">Explore</h2>
          {videos.length > 1 && (
            <nav aria-label="Explore" className="section-tabs">
              {videos.map((option) => (
                <a
                  key={option}
                  href={'#/tools/discover/' + option}
                  aria-current={option === kind ? 'page' : undefined}
                >
                  {option === 'movies' ? 'Movies' : 'TV shows'}
                </a>
              ))}
            </nav>
          )}
          <Explore
            saves={saves}
            key={kind}
            kind={kind}
            userId={user.id}
            request={request}
            choose={choose}
            added={{}}
            writable={context.writable}
            requestable
            onAddError={(item, error) => setNotice({ title: item.title, error })}
            onRequested={(item) => setNotice({ title: item.title })}
          />
          {selected && (
            <CatalogPreview
              saves={context.writable ? saves : undefined}
              pager={pager}
              kind={kind}
              selected={selected}
              libraryId={selected.libraryId}
              request={request}
              admin={false}
              writable={context.writable}
              close={() => choose(undefined)}
            />
          )}
        </section>
      )}
      {notice && (
        <div className="explore-notice request-notice">
          {notice.error ? (
            <span role="alert">
              {notice.title}: {notice.error}
            </span>
          ) : (
            <span role="status">
              <Check aria-hidden /> {notice.title} requested. An administrator will review it.
            </span>
          )}
          <a href="#/requests">My requests</a>
          <button
            className="icon"
            aria-label="Dismiss notice"
            onClick={() => setNotice(undefined)}
          >
            <X />
          </button>
        </div>
      )}
    </>
  )
}
