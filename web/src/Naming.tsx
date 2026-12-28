import { useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { FilePenLine, ArrowRight } from 'lucide-react'
import type { Api } from './api'
import type { ItemDetail, Section } from './types'
import './naming.css'

type Props = { request: Api; writable: boolean }
const labels = { movies: 'Movies', tv: 'TV episodes', music: 'Tracks', books: 'Books' }
const extensions = { movies: 'mkv', tv: 'mkv', music: 'flac', books: 'epub' }
type Pattern = {
  mediaType: keyof typeof labels
  field: string
  pattern: string
  default: string
  variables: Record<string, string>
}
type Settings = { files: Pattern[] }
const endpoint = 'settings/naming-patterns'

export default function Naming({ request, writable }: Props) {
  const cache = useQueryClient()
  const { data, error, isLoading } = useQuery({
    queryKey: [endpoint],
    queryFn: ({ signal }) => request<Settings>(endpoint, undefined, signal),
  })
  const [media, select] = useState<Pattern['mediaType']>('movies')
  const [drafts, setDrafts] = useState<Partial<Record<Pattern['mediaType'], string>>>({})
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const [issue, setIssue] = useState('')
  const current = data?.files.find((row) => row.mediaType === media)
  if (error) return <p role="alert">{error.message}</p>
  if (isLoading || !current) return <p role="status">Loading patterns…</p>
  const pattern = drafts[media] ?? current.pattern
  const example = pattern
    .replace(/\{(\w+)\}/g, (token, key) =>
      Object.hasOwn(current.variables, key) ? current.variables[key] : token
    )
    .trim()
  function edit(value: string) {
    setDrafts({ ...drafts, [media]: value })
    setIssue('')
    setNotice('')
  }
  return (
    <section className="naming">
      <h2>File naming</h2>
      <p>
        Saving a pattern leaves your library unchanged. Preview and confirm renames from a movie, TV
        show, artist or author.
      </p>
      <form
        onSubmit={async (e) => {
          e.preventDefault()
          if (!writable || busy) return
          setBusy(true)
          setIssue('')
          setNotice('')
          try {
            const updated = await request<Settings>(
              endpoint,
              { mediaType: media, patterns: { [current.field]: pattern } },
              undefined,
              'PUT'
            )
            cache.setQueryData([endpoint], updated)
            setDrafts({ ...drafts, [media]: undefined })
            setNotice('Pattern saved.')
          } catch (e) {
            setIssue((e as Error).message)
          } finally {
            setBusy(false)
          }
        }}
      >
        <label>
          Library
          <select
            value={media}
            disabled={busy}
            onChange={(e) => {
              select(e.target.value as Pattern['mediaType'])
              setIssue('')
              setNotice('')
            }}
          >
            {data?.files.map((row) => (
              <option key={row.mediaType} value={row.mediaType}>
                {labels[row.mediaType]}
              </option>
            ))}
          </select>
        </label>
        <label>
          File name pattern
          <input
            value={pattern}
            required
            maxLength={180}
            disabled={busy || !writable}
            onChange={(e) => edit(e.target.value)}
          />
        </label>
        <div className="naming-vars">
          {Object.keys(current.variables).map((name) => (
            <button
              type="button"
              disabled={busy || !writable}
              key={name}
              onClick={() => edit(pattern + '{' + name + '}')}
            >
              {'{' + name + '}'}
            </button>
          ))}
        </div>
        <output>
          <small>Example</small>
          {example + '.' + extensions[media]}
        </output>
        <p>
          Folders and file extensions stay the same. Sidecar files such as subtitles keep their
          current names.
        </p>
        {writable ? (
          <div>
            <button className="primary" disabled={busy || pattern === current.pattern}>
              Save pattern
            </button>
            <button
              type="button"
              disabled={busy || pattern === current.default}
              onClick={() => edit(current.default)}
            >
              Use default
            </button>
          </div>
        ) : (
          <p>Read only</p>
        )}
        {issue && <p role="alert">{issue}</p>}
        {notice && <p role="status">{notice}</p>}
      </form>
    </section>
  )
}

type RenameProps = Props & { item: ItemDetail; section: Section; refresh: () => void }
type Preview = { items: { from: string; to: string }[]; token: string }
type Result = { moved: number; retained: string[] }
export function RenameItem(props: RenameProps) {
  if (!props.writable || !['movies', 'tvshows', 'artists', 'authors'].includes(props.section))
    return null
  return <Rename key={props.section + props.item.id} {...props} />
}
function Rename({ request, item, section, refresh }: RenameProps) {
  const cache = useQueryClient()
  const [preview, setPreview] = useState<Preview>()
  const [error, setError] = useState('')
  const [message, setMessage] = useState('')
  const [busy, setBusy] = useState(false)
  const path = section + '/' + item.id + '/rename'
  async function run(token?: string) {
    if (busy) return
    setBusy(true)
    setMessage('')
    setError('')
    try {
      if (!token) {
        const plan = await request<Preview>(path + '?preview=true', undefined, undefined, 'POST')
        if (plan.items.length) setPreview(plan)
        else setMessage('No files need renaming.')
      } else {
        const result = await request<Result>(path, { token })
        setPreview(undefined)
        setMessage(result.moved + (result.moved === 1 ? ' file renamed.' : ' files renamed.'))
        if (result.retained.length)
          setError(
            'Check these original names before removing any duplicates: ' +
              result.retained.join(', ')
          )
        void cache.invalidateQueries({ queryKey: ['media-links', section + '/' + item.id] })
        refresh()
      }
    } catch (e) {
      setPreview(undefined)
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <>
      {!preview && (
        <button disabled={busy} onClick={() => run()}>
          <FilePenLine />
          {busy ? 'Checking files…' : 'Preview rename'}
        </button>
      )}
      {preview && (
        <section className="rename-plan">
          <h2>Review file names</h2>
          <p>
            Only these files will change. Folders and subtitles keep their names. Preview expires in
            five minutes.
          </p>
          <ul aria-label="File name changes" tabIndex={0}>
            {preview.items.map(({ from, to }) => (
              <li key={from}>
                <span>{from}</span>
                <ArrowRight />
                <strong>{to}</strong>
              </li>
            ))}
          </ul>
          <div>
            <button disabled={busy} className="primary" onClick={() => run(preview.token)}>
              {busy
                ? 'Renaming…'
                : 'Rename ' +
                  preview.items.length +
                  (preview.items.length === 1 ? ' file' : ' files')}
            </button>
            <button disabled={busy} onClick={() => setPreview(undefined)}>
              Cancel
            </button>
          </div>
        </section>
      )}
      {message && <p role="status">{message}</p>}
      {error && <p role="alert">{error}</p>}
    </>
  )
}
