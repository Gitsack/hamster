import { useId, useLayoutEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ChevronDown, Folder, Plus, X } from 'lucide-react'
import type { Api } from './api'
import type { Section } from './types'
import { CatalogCover } from './CatalogCover'

type Choice = { id: string; name: string; mediaType: string | null }
type Props = {
  request: Api
  media: string
  section: Section
  draft: {
    title: string
    providerId?: string
    creator?: string | null
    image?: string | null
    year?: number | null
  }
  busy: boolean
  error: string
  close: () => void
  save: (event: FormEvent<HTMLFormElement>) => void
  fields: ReactNode
  children?: ReactNode
  needsCreator?: boolean
}

export function LibraryDialog({
  request,
  media,
  section,
  draft,
  busy,
  error,
  close,
  save,
  fields,
  children,
  needsCreator,
}: Props) {
  const titleId = useId()
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  const options = useQuery({
    queryKey: ['discovery-options'],
    queryFn: ({ signal }) =>
      Promise.all([
        request<Choice[]>('rootfolders', undefined, signal),
        request<Choice[]>('qualityprofiles', undefined, signal),
        request<Record<string, string | null>>('qualityprofiles/defaults', undefined, signal),
      ]),
    staleTime: 0,
  })
  const [allRoots = [], allProfiles = [], defaults = {}] = options.data ?? []
  const [roots, profiles] = [allRoots, allProfiles].map((rows) =>
    rows.filter((r) => !r.mediaType || r.mediaType === media)
  )
  // The server applies the same default when a request names no profile.
  const profile = profiles.find((p) => p.id === defaults[media])?.id ?? profiles[0]?.id
  const [summary, setSummary] = useState({
    title: draft.title,
    creator: draft.creator,
    year: String(draft.year ?? ''),
  })
  const online = !!draft.providerId
  return (
    <dialog
      ref={ref}
      className="discover-add"
      aria-labelledby={titleId}
      onCancel={(e) => {
        e.preventDefault()
        if (!busy) close()
      }}
    >
      <form
        onSubmit={save}
        className="discover-form"
        onChange={(event) => {
          if (!online) return
          const data = new FormData(event.currentTarget)
          setSummary({
            title: String(data.get('title') ?? draft.title),
            creator: String(data.get('creator') ?? draft.creator ?? ''),
            year: String(data.get('year') ?? ''),
          })
        }}
      >
        <div className="discover-form-head">
          <h2 id={titleId}>{online ? 'Add to library' : 'Add manually'}</h2>
          <button
            type="button"
            className="icon"
            aria-label="Close library options"
            onClick={close}
            disabled={busy}
          >
            <X />
          </button>
        </div>
        {online ? (
          <>
            <div className="library-selection">
              <CatalogCover section={section} src={draft.image} />
              <div>
                <strong>{summary.title}</strong>
                <p>{[summary.creator, summary.year].filter(Boolean).join(' · ')}</p>
              </div>
            </div>
            {fields && (
              <details open={needsCreator || undefined}>
                <summary>
                  Title details <ChevronDown />
                </summary>
                {fields}
              </details>
            )}
          </>
        ) : (
          fields
        )}
        {children}
        {options.error ? (
          <p role="alert">{options.error.message}</p>
        ) : options.isLoading ? (
          <p role="status">Loading library folders…</p>
        ) : !roots.length ? (
          <p>
            Add a compatible folder in <a href="#/tools/media">Settings</a> first.
          </p>
        ) : (
          <>
            {roots.length === 1 ? (
              <div className="library-folder">
                <Folder />
                <output aria-label="Library folder">{roots[0].name}</output>
                <input type="hidden" name="root" value={roots[0].id} />
              </div>
            ) : (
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
            )}
            {profiles.length > 0 && (
              <label>
                Quality profile
                <select name="profile" defaultValue={profile}>
                  {profiles.map((r) => (
                    <option key={r.id} value={r.id}>
                      {r.name}
                    </option>
                  ))}
                </select>
              </label>
            )}
          </>
        )}
        {error && <p role="alert">{error}</p>}
        <div className="discover-form-actions">
          <button type="button" disabled={busy} onClick={close}>
            Cancel
          </button>
          <button className="primary" disabled={busy || !roots.length || !!options.error}>
            <Plus />
            {busy ? 'Adding…' : 'Add to library'}
          </button>
        </div>
      </form>
    </dialog>
  )
}
