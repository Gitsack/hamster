import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { ArrowRight, Search, X } from 'lucide-react'
import { useQuery } from '@tanstack/react-query'
import type { Context } from './Tools'
import type { Section } from './types'
import { Availability, type Owned } from './Availability'
import { CatalogCover } from './CatalogCover'
import { pageHref, pages, toolSlug, toolRoute } from './navigation'
import { findSettings } from './settingsIndex'
import { settingsArea } from './Settings'
import { isSeries, kindNames } from './kinds'
import { isRequestSection } from './requestState'

const mac = /Mac|iPhone|iPad/.test(navigator.platform)
const triggers = { header: 'icon finder-small', overview: 'finder-trigger', tab: 'finder-tab' }
const shortcut = mac ? '⌘ K' : 'Ctrl K'

export function SettingsFinder({
  variant,
  context,
  active,
}: {
  variant: 'header' | 'overview' | 'tab'
  context: Context
  active?: boolean
}) {
  const [open, setOpen] = useState(false)
  useEffect(() => {
    function key(e: KeyboardEvent) {
      if (
        !(e.metaKey || e.ctrlKey) ||
        e.altKey ||
        e.shiftKey ||
        e.key.toLowerCase() !== 'k' ||
        e.defaultPrevented ||
        e.isComposing ||
        // Leave dialogs with unsaved work alone. Title details are a page and stay searchable.
        document.querySelector('dialog[open]:not([data-finder])') ||
        // Ctrl-K deletes to the end of the line in macOS text fields.
        (mac &&
          !e.metaKey &&
          e.target instanceof Element &&
          e.target.closest('input,textarea,[contenteditable]'))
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
        className={triggers[variant]}
        data-active={active}
        aria-label="Search Hamster"
        aria-haspopup="dialog"
        aria-keyshortcuts="Control+K Meta+K"
        title={'Search Hamster (' + shortcut + ')'}
        onClick={() => setOpen(true)}
      >
        <Search />
        {variant === 'tab' ? (
          'Search'
        ) : (
          <>
            <span>Search Hamster</span>
            <kbd>{shortcut}</kbd>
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
  kind?: string
} & Owned
type Option = {
  id: string
  name: string
  href: string
  group: string
  detail?: string
  image?: string
  section?: Section
  icon?: typeof Search
  owned?: Owned
}

function kindLabel({ section, kind }: { section: Section; kind?: string }) {
  if (section === 'authors' && isSeries(kind)) return kindNames[kind!] + ' series'
  return kindNames[kind ?? ''] ?? sections[section]
}
// Artists and authors only carry a status once something of theirs is owned or requested.
function status(item: Hit) {
  const creator = item.section === 'artists' || item.section === 'authors'
  return !creator || item.hasFile || item.requested ? item : undefined
}
function FinderDialog({ close, context }: { close: () => void; context: Context }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [query, setQuery] = useState('')
  const [active, setActive] = useState('')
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
  const results: Option[] = []
  const destinations: Option[] = findSettings(term)
    .filter(([page]) => toolRoute('tools', toolSlug(page), user.isAdmin))
    .map(([page, name, , suffix]) => {
      const href = pageHref(page) + (suffix ?? '')
      const setting = user.isAdmin && (page === 'Settings' || settingsArea(page))
      return { id: href, href, name, icon: pages[page], group: setting ? 'Settings' : 'Pages' }
    })
  const suggestions: Option[] = []
  if (Array.from(term).length >= 2) {
    const transfers: Option[] = []
    if (submitted === term)
      for (const item of matches.data ?? []) {
        if (item.section === 'transfer') {
          const suffix =
            item.note === 'failed'
              ? '/failed?q=' + encodeURIComponent(term)
              : item.note === 'importing'
                ? '/importing'
                : '?download=' + item.id
          transfers.push({
            id: item.id,
            group: 'Activity',
            name: item.title,
            href: '#/tools/activity' + suffix,
            detail: item.note,
            image: item.art,
            section: 'movies',
          })
        } else if (enabled.includes(item.section)) {
          if (suggestions.length < 2 && item.tmdbId && /^[1-9]\d{0,8}$/.test(item.tmdbId)) {
            const href = '#/tools/discover/' + item.section + '?lane=similar&id=' + item.tmdbId
            suggestions.push({
              id: href,
              group: 'Explore',
              name: 'More like ' + item.title,
              href,
              icon: pages.Discover,
            })
          }
          results.push({
            id: item.id,
            group: 'Library',
            name: item.title,
            href: '#/' + item.section + '/' + item.id,
            detail: [kindLabel({ section: item.section, kind: item.kind }), item.note].filter(Boolean).join(' · '),
            image: item.art,
            section: item.section,
            owned: status(item),
          })
        }
      }
    results.push(...transfers)
    if (submitted === term && !matches.isPending)
      for (const section of enabled.filter(isRequestSection)) {
        const href = '#/tools/discover/' + section + '?lookup=1&q=' + encodeURIComponent(term)
        suggestions.push({
          id: href,
          group: user.isAdmin ? 'Search providers' : 'Beyond your library',
          name: sections[section] + ' search · ' + term,
          detail: !user.isAdmin && context.writable ? 'Find and request' : undefined,
          section,
          href,
        })
      }
  }
  for (const group of ['Pages', 'Settings'])
    results.push(...destinations.filter((option) => option.group === group))
  results.push(...suggestions)
  // Library matches arrive after pages, so follow the chosen result rather than its position.
  const index = Math.max(
    0,
    results.findIndex((option) => option.id === active)
  )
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
      aria-label="Search Hamster"
      onClick={(e) => {
        if (e.target === e.currentTarget) close()
      }}
    >
      <div>
        <Search />
        <input
          role="combobox"
          aria-label="Search Hamster"
          maxLength={120}
          placeholder={user.isAdmin ? 'Library, pages and settings…' : 'Library, pages and new titles…'}
          aria-expanded="true"
          aria-controls="finder-results"
          aria-autocomplete="list"
          aria-activedescendant={results.length ? 'destination-' + index : undefined}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value)
            setActive('')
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
              const step = e.key === 'ArrowDown' ? 1 : -1
              setActive(results[(index + results.length + step) % results.length].id)
            }
          }}
        />
        <button className="icon" aria-label="Close finder" onClick={close}>
          <X />
        </button>
      </div>
      <div id="finder-results" role="listbox" aria-label="Destinations">
        {results.map(({ id, name, href, icon: Icon, detail, section, image, group, owned }, i) => (
          <div key={id}>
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
              <span className="finder-name">
                {name}
                {detail && <small>{detail}</small>}
              </span>
              {owned && <Availability movie={owned} />}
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
