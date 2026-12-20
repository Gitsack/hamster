import { useState, useDeferredValue } from 'react'
import { useQueries } from '@tanstack/react-query'
import type { Context } from './Tools'
import { asItem, type RecordData } from './catalog'
import { StreamingBadges } from './StreamingBadges'
import { CatalogCover } from './CatalogCover'

// Members have catalog access but cannot run external indexer or provider searches.
export default function LibrarySearch({ context }: { context: Context }) {
  const [query, setQuery] = useState('')
  const term = useDeferredValue(query.trim().toLowerCase())
  const { request, user, enabled } = context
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
    <section className="library-search">
      <h1>Search your library</h1>
      <input
        type="search"
        aria-label="Search your library"
        placeholder="Title, artist, genre or year"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
      />
      {term && results.some((r) => r.isError) && (
        <p role="alert">Some collections are unavailable.</p>
      )}
      {term && !matches.length && (
        <p role="status">
          {results.some((r) => r.isPending) ? 'Searching…' : 'No matching titles.'}
        </p>
      )}
      {matches.slice(0, 100).map(({ item, section }) => (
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
        </a>
      ))}
      {matches.length > 100 && (
        <p>Showing the first 100 matches. Narrow your search to see more.</p>
      )}
    </section>
  )
}
