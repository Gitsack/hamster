import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { ArrowRight, Search, X } from 'lucide-react'
import { useQuery } from '@tanstack/react-query'
import type { Context } from './Tools'
import type { Section } from './types'
import { CatalogCover } from './CatalogCover'
import { pages, toolSlug, toolRoute } from './navigation'
import { findSettings } from './settingsIndex'

export function SettingsFinder({ overview, context }: { overview: boolean; context: Context }) {
  const [open, setOpen] = useState(false)
  const shortcut = /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘ K' : 'Ctrl K'
  useEffect(() => {
    function key(e: KeyboardEvent) {
      if (
        !(e.metaKey || e.ctrlKey) ||
        e.altKey ||
        e.shiftKey ||
        e.key.toLowerCase() !== 'k' ||
        e.defaultPrevented ||
        document.querySelector('dialog[open]') ||
        (e.target instanceof Element && e.target.closest('input,textarea,select,[contenteditable]'))
      )
        return
      e.preventDefault()
      setOpen(true)
    }
    function close() {
      setOpen(false)
    }
    document.addEventListener('keydown', key)
    window.addEventListener('hashchange', close)
    return () => {
      document.removeEventListener('keydown', key)
      window.removeEventListener('hashchange', close)
    }
  }, [])
  return (
    <>
      <button
        className={overview ? 'finder-trigger' : 'icon finder-small'}
        aria-label={context.user.isAdmin ? 'Find settings and pages' : 'Search Hamster'}
        aria-haspopup="dialog"
        title={'Find settings and pages (' + shortcut + ')'}
        onClick={() => setOpen(true)}
      >
        <Search />
        {overview && (
          <>
            Search Hamster<kbd>{shortcut}</kbd>
          </>
        )}
      </button>
      {open &&
        createPortal(
          <FinderDialog context={context} close={() => setOpen(false)} />,
          document.body
        )}
    </>
  )
}

const sections = {
  movies: 'Movie',
  tvshows: 'TV show',
  books: 'Book',
  artists: 'Artist',
  authors: 'Author',
  albums: 'Album',
}
type Hit = {
  section: Section | 'transfer'
  id: string
  title: string
  note?: string
  art?: string
  tmdbId?: string
}
type Option = {
  name: string
  href: string
  group: string
  detail?: string
  image?: string
  section?: Section
  icon?: typeof Search
}
function FinderDialog({ close, context }: { close: () => void; context: Context }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [query, setQuery] = useState('')
  const [active, setActive] = useState(0)
  const { request, user, enabled } = context
  const term = query.trim()
  const [submitted, setSubmitted] = useState('')
  useEffect(() => {
    const timer = setTimeout(() => setSubmitted(term), 180)
    return () => clearTimeout(timer)
  }, [term])
  const matches = useQuery({
    queryKey: ['finder', user.id, submitted],
    enabled: submitted === term && Array.from(term).length >= 2,
    queryFn: ({ signal }) =>
      request<Hit[]>('finder?q=' + encodeURIComponent(submitted), undefined, signal),
    staleTime: 5000,
  })
  const results: Option[] = findSettings(term)
    .filter(([page]) => toolRoute('tools', toolSlug(page), user.isAdmin))
    .map(([page, name, , suffix]) => ({
      name,
      icon: pages[page],
      href: '#/tools/' + toolSlug(page) + (suffix ?? ''),
      group: 'Pages',
    }))
  if (Array.from(term).length >= 2) {
    const related: Option[] = []
    if (submitted === term)
      for (const item of matches.data ?? []) {
        if (item.section === 'transfer') {
          const suffix =
            item.note === 'failed'
              ? '/failed?q=' + encodeURIComponent(term)
              : item.note === 'importing'
                ? '/importing'
                : '?download=' + item.id
          results.push({
            group: 'Activity',
            name: item.title,
            href: '#/tools/activity' + suffix,
            detail: item.note,
            image: item.art,
            section: 'movies',
          })
        } else if (enabled.includes(item.section)) {
          if (related.length < 2 && item.tmdbId && /^[1-9]\d{0,8}$/.test(item.tmdbId)) {
            related.push({
              group: 'Explore',
              name: 'More like ' + item.title,
              href: '#/tools/discover/' + item.section + '?lane=similar&id=' + item.tmdbId,
              icon: pages.Discover,
            })
          }
          results.push({
            group: 'Library',
            name: item.title,
            href: '#/' + item.section + '/' + item.id,
            detail: [sections[item.section], item.note].filter(Boolean).join(' · '),
            image: item.art,
            section: item.section,
          })
        }
      }
    results.push(...related)
    if (user.isAdmin && submitted === term && !matches.isPending)
      for (const section of enabled.filter((s) => s !== 'authors' && s !== 'artists')) {
        results.push({
          group: 'Search providers',
          name: sections[section] + ' search · ' + term,
          section,
          href: '#/tools/discover/' + section + '?lookup=1&q=' + encodeURIComponent(term),
        })
      }
  }
  const index = Math.max(0, Math.min(active, results.length - 1))
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    element.querySelector('input')?.focus()
    return () => element.close()
  }, [])
  useLayoutEffect(() => {
    if (dialog.current?.open)
      dialog.current.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'nearest' })
  }, [active, query])
  return (
    <dialog
      onCancel={close}
      className="settings-finder"
      ref={dialog}
      aria-label={context.user.isAdmin ? 'Find settings and pages' : 'Search Hamster'}
      onClick={(e) => {
        if (e.target === e.currentTarget) close()
      }}
    >
      <div>
        <Search />
        <input
          role="combobox"
          aria-label={context.user.isAdmin ? 'Find settings and pages' : 'Search Hamster'}
          maxLength={120}
          placeholder="Titles, downloads and pages…"
          aria-expanded="true"
          aria-controls="finder-results"
          aria-autocomplete="list"
          aria-activedescendant={results.length ? 'destination-' + index : undefined}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value)
            setActive(0)
          }}
          onKeyDown={(e) => {
            if (e.nativeEvent.isComposing) return
            if (!results.length) {
              if (e.key === 'Enter') setSubmitted(term)
              return
            }
            if (e.key === 'Enter') {
              e.preventDefault()
              dialog.current?.querySelector<HTMLAnchorElement>('[aria-selected=true]')?.click()
            } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
              e.preventDefault()
              setActive(
                (index + results.length + (e.key === 'ArrowDown' ? 1 : -1)) % results.length
              )
            }
          }}
        />
        <button className="icon" aria-label="Close finder" onClick={close}>
          <X />
        </button>
      </div>
      <div id="finder-results" role="listbox" aria-label="Destinations">
        {results.map(({ name, href, icon: Icon, detail, section, image, group }, i) => (
          <div key={href + i}>
            {results[i - 1]?.group !== group && <small className="finder-group">{group}</small>}
            <a
              id={'destination-' + i}
              href={href}
              role="option"
              aria-selected={i === index}
              tabIndex={-1}
              onClick={close}
            >
              {Icon ? <Icon /> : section && <CatalogCover section={section} src={image} />}
              <span>
                {name}
                {detail && <small>{detail}</small>}
              </span>
              <ArrowRight />
            </a>
          </div>
        ))}
      </div>
      {matches.isFetching || (term.length >= 2 && submitted !== term) ? (
        <p role="status">Searching…</p>
      ) : matches.isError ? (
        <p role="status">Library search unavailable.</p>
      ) : (
        !results.length && <p role="status">No matching titles or pages.</p>
      )}
    </dialog>
  )
}
