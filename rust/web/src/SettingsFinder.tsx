import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { ArrowRight, Search, X } from 'lucide-react'
import { pages, toolSlug } from './navigation'
import { findSettings } from './settingsIndex'

export function SettingsFinder({ overview }: { overview: boolean }) {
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
        aria-label="Find settings and pages"
        aria-haspopup="dialog"
        title={'Find settings and pages (' + shortcut + ')'}
        onClick={() => setOpen(true)}
      >
        <Search />
        {overview && (
          <>
            Find settings and pages<kbd>{shortcut}</kbd>
          </>
        )}
      </button>
      {open && createPortal(<FinderDialog close={() => setOpen(false)} />, document.body)}
    </>
  )
}

function FinderDialog({ close }: { close: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [query, setQuery] = useState('')
  const [active, setActive] = useState(0)
  const results = findSettings(query)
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
      aria-label="Find settings and pages"
      onClick={(e) => {
        if (e.target === e.currentTarget) close()
      }}
    >
      <div>
        <Search />
        <input
          role="combobox"
          aria-label="Find settings and pages"
          placeholder="Search settings and pages…"
          aria-expanded="true"
          aria-controls="finder-results"
          aria-autocomplete="list"
          aria-activedescendant={results.length ? 'destination-' + active : undefined}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value)
            setActive(0)
          }}
          onKeyDown={(e) => {
            if (!results.length || e.nativeEvent.isComposing) return
            if (e.key === 'Enter') {
              e.preventDefault()
              dialog.current?.querySelector<HTMLAnchorElement>('[aria-selected=true]')?.click()
            } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
              e.preventDefault()
              setActive(
                (active + results.length + (e.key === 'ArrowDown' ? 1 : -1)) % results.length
              )
            }
          }}
        />
        <button className="icon" aria-label="Close finder" onClick={close}>
          <X />
        </button>
      </div>
      <div id="finder-results" role="listbox" aria-label="Destinations">
        {results.map(([page, name, , suffix], i) => {
          const Icon = pages[page]
          return (
            <a
              key={name}
              id={'destination-' + i}
              href={'#/tools/' + toolSlug(page) + (suffix ?? '')}
              role="option"
              aria-selected={i === active}
              tabIndex={-1}
              onClick={close}
            >
              <Icon />
              {name}
              <ArrowRight />
            </a>
          )
        })}
      </div>
      {!results.length && <p role="status">No matches. Try “subtitles” or “backups”.</p>}
    </dialog>
  )
}
