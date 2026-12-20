import { StreamingBadges } from './StreamingBadges'
import { CatalogCover } from './CatalogCover'
import { useEffect, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ChevronRight } from 'lucide-react'
import type { Context } from './Tools'
import type { Section } from './types'
import { useSort } from './useSort'
import './home.css'

const labels = { movies: 'Movies', tvshows: 'TV episodes', albums: 'Albums', books: 'Books' }
type Kind = keyof typeof labels
type Item = {
  tmdbId?: string
  section: Kind
  id: string
  title: string
  subtitle: string
  art: string | null
}

export default function Missing({
  context,
  open,
}: {
  context: Context
  open: (section: Section, id: string) => void
}) {
  const { request, enabled, user } = context
  const [text, setText] = useState('')
  const [section, setSection] = useState('')
  const [{ q, offset }, setPage] = useState({ q: '', offset: 0 })
  const order = useSort('missing', context)
  const sections = (Object.keys(labels) as Kind[]).filter((section) => enabled.includes(section))
  useEffect(() => {
    const timer = setTimeout(() => setPage({ q: text, offset: 0 }), 200)
    return () => clearTimeout(timer)
  }, [text])
  const path =
    'missing?' +
    new URLSearchParams({
      sections: section || sections.join(','),
      q,
      offset: String(offset),
      sort: order.sort,
    })
  const { data, error, isPending } = useQuery({
    queryKey: ['library', user.id, path],
    queryFn: ({ signal }) => request<{ items: Item[]; total: number }>(path, undefined, signal),
  })
  return (
    <section className="home" aria-label="Missing media">
      <div className="home-tools">
        <input
          type="search"
          aria-label="Search missing titles"
          placeholder="Search missing titles"
          maxLength={200}
          value={text}
          onChange={(e) => setText(e.target.value)}
        />
        <select
          aria-label="Media type"
          value={section}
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
      <p>Wanted titles without a file. Upcoming episodes appear after they air.</p>
      {(error || order.error) && <p role="alert">{error?.message || order.error}</p>}
      {isPending && <p role="status">Loading missing titles…</p>}
      {data && (
        <>
          <p role="status">
            {data.total ? data.total.toLocaleString() + ' missing' : 'No missing titles found.'}
          </p>
          <div className="home-results">
            {data.items.map((row, i) => (
              <button
                key={row.id + i}
                className="home-result"
                onClick={() => open(row.section, row.id)}
              >
                <CatalogCover section={row.section} src={row.art} />
                <span className="home-copy">
                  <strong>{row.title}</strong>
                  <small>{[labels[row.section], row.subtitle].filter(Boolean).join(' · ')}</small>
                </span>
                {row.tmdbId && (
                  <StreamingBadges
                    request={request}
                    kind={row.section === 'movies' ? 'movie' : 'tv'}
                    title={row.title}
                    id={String(row.tmdbId)}
                  />
                )}
                <ChevronRight />
              </button>
            ))}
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
