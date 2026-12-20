import { useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Download, Plus, Play, X } from 'lucide-react'
import type { Api } from './api'
import './versions.css'

type Props = { request: Api; writable: boolean; movieId?: string }
type Profile = {
  id?: string
  name: string
  label: string
  maxHeight: number
  quality: string
  audio: string
  subtitles: boolean
  auto?: boolean
  forTv?: boolean
  forMovies?: boolean
}
type Copy = {
  id: string
  label: string
  status: string
  size?: number
  error?: string
  retry?: boolean
}
type Movie = { id: string; title: string; year: number | null; hasFile: boolean }
type Data = { profiles: Profile[]; versions: Copy[] }
const preset = {
  name: 'Mobile',
  label: 'Mobile',
  maxHeight: 720,
  quality: 'balanced',
  audio: 'stereo',
  subtitles: true,
}
const describe = (p: Profile) =>
  p.maxHeight +
  'p · ' +
  p.quality +
  ' · ' +
  (p.audio === 'stereo' ? 'stereo' : 'original audio') +
  (p.subtitles ? ' · subtitles' : '')
const message = (e: unknown) => (e instanceof Error ? e.message : 'Request failed.')

export function MovieVersions(props: Props & { movieId: string }) {
  const [open, setOpen] = useState(false)
  return (
    <details className="version-disclosure" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>Movie copies</summary>
      {open && <Copies key={props.movieId} {...props} />}
    </details>
  )
}
function Copies({ request, writable, movieId }: Props & { movieId: string }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [playing, setPlaying] = useState('')
  const q = useQuery({
    queryKey: ['movie-versions', movieId],
    queryFn: ({ signal }) => request<Data>('movies/' + movieId + '/versions', undefined, signal),
    staleTime: 0,
    refetchInterval: (query) =>
      query.state.data?.versions.some((v) => !v.retry && ['queued', 'encoding'].includes(v.status))
        ? 5000
        : false,
  })
  async function make(p: Profile) {
    if (
      !writable ||
      busy ||
      !window.confirm(
        'Create a ' +
          p.label +
          ' copy next to the original? Encoding can take a while and needs temporary disk space.'
      )
    )
      return
    setBusy(true)
    setError('')
    try {
      await request('movies/' + movieId + '/versions', { profileId: p.id })
      await q.refetch()
    } catch (e) {
      setError(message(e))
    } finally {
      setBusy(false)
    }
  }
  const versions = q.data?.versions ?? []
  const profiles = q.data?.profiles ?? []
  const options = profiles.filter((p) => !versions.some((v) => v.label === p.label && !v.retry))
  return (
    <section className="movie-versions">
      {error && <p role="alert">{error}</p>}
      {q.isPending && <p>Loading copies…</p>}
      {q.isError && <p role="alert">Couldn’t load copies.</p>}
      {versions.map((v) => (
        <div key={v.id} className="version-line">
          <div>
            <strong>{v.label}</strong>
            <p>
              {v.retry ? 'Retry available' : v.status}
              {v.size ? ' · ' + (v.size / 1048576).toFixed(1) + ' MiB' : ''}
            </p>
            {v.error && <p role="alert">{v.error}</p>}
          </div>
          {v.status === 'ready' && (
            <>
              <button disabled={busy} onClick={() => setPlaying(playing === v.id ? '' : v.id)}>
                {playing === v.id ? (
                  <>
                    <X />
                    Close
                  </>
                ) : (
                  <>
                    <Play />
                    Play
                  </>
                )}
              </button>
              <a
                aria-label={'Download ' + v.label}
                href={'/api/v1/versions/' + v.id + '/download'}
                download
              >
                <Download />
              </a>
              {playing === v.id && (
                <video
                  controls
                  autoPlay
                  playsInline
                  src={'/api/v1/versions/' + v.id + '/download?play=true'}
                  aria-label={v.label}
                />
              )}
            </>
          )}
        </div>
      ))}
      {writable &&
        options.map((p) => (
          <div key={p.id} className="version-line">
            <div>
              <strong>{p.name}</strong>
              <p>{describe(p)}</p>
            </div>
            <button
              onClick={() => make(p)}
              disabled={busy || versions.some((v) => v.status === 'encoding' && !v.retry)}
            >
              <Plus />
              Create copy
            </button>
          </div>
        ))}
      {q.data && !versions.length && (!writable || !profiles.length) && (
        <p>
          {writable ? 'Create a movie profile under Versions to get started.' : 'No copies yet.'}
        </p>
      )}
    </section>
  )
}

export default function Versions({ request, writable, movieId }: Props) {
  const cache = useQueryClient()
  const [selected, setSelected] = useState(movieId ?? '')
  const [edit, setEdit] = useState<Profile>()
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const movies = useQuery({
    queryKey: ['version-movies'],
    queryFn: ({ signal }) => request<Movie[]>('movies', undefined, signal),
    enabled: !movieId,
  })
  const profiles = useQuery({
    queryKey: ['versionprofiles'],
    queryFn: ({ signal }) => request<{ profiles: Profile[] }>('versionprofiles', undefined, signal),
  })
  async function change(body?: Profile) {
    if (!edit || busy || !writable) return
    if (!body && !window.confirm('Remove this profile? Finished copies will stay on disk.')) return
    setBusy(true)
    setError('')
    try {
      await request(
        'versionprofiles' + (edit.id ? '/' + edit.id : ''),
        body,
        undefined,
        !body ? 'DELETE' : edit.id ? 'PUT' : 'POST'
      )
      setEdit(undefined)
      await Promise.all([
        profiles.refetch(),
        cache.invalidateQueries({ queryKey: ['movie-versions'] }),
      ])
    } catch (e) {
      setError(message(e))
    } finally {
      setBusy(false)
    }
  }
  function save(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const f = new FormData(e.currentTarget)
    void change({
      name: String(f.get('name')),
      label: String(f.get('label')),
      maxHeight: Number(f.get('maxHeight')),
      quality: String(f.get('quality')),
      audio: String(f.get('audio')),
      subtitles: f.has('subtitles'),
    })
  }
  return (
    <div className="versions-view">
      <h2>Movie versions</h2>
      <p>
        Make smaller MKV copies with H.264 video. Hamster keeps the original and saves a copy only
        if it’s smaller.
      </p>
      {!movieId && (
        <select aria-label="Movie" value={selected} onChange={(e) => setSelected(e.target.value)}>
          <option value="">Choose a movie on disk</option>
          {movies.data
            ?.filter((m) => m.hasFile)
            .map((m) => (
              <option key={m.id} value={m.id}>
                {m.title}
                {m.year ? ' (' + m.year + ')' : ''}
              </option>
            ))}
        </select>
      )}
      {movies.isError && <p role="alert">Couldn’t load movies.</p>}
      {selected && (
        <Copies key={selected} movieId={selected} request={request} writable={writable} />
      )}
      <div className="version-heading">
        <h2>Profiles</h2>
        {writable && !edit && (
          <button onClick={() => setEdit(preset)}>
            <Plus />
            Add profile
          </button>
        )}
      </div>
      {profiles.isError && <p role="alert">Couldn’t load profiles.</p>}
      {error && <p role="alert">{error}</p>}
      {edit ? (
        <form onSubmit={save}>
          <label>
            Name
            <input name="name" required maxLength={64} defaultValue={edit.name} />
          </label>
          <label>
            File label
            <input
              name="label"
              required
              readOnly={!!edit.id}
              maxLength={64}
              defaultValue={edit.label}
            />
          </label>
          <label>
            Maximum height
            <select name="maxHeight" defaultValue={edit.maxHeight}>
              {[480, 720, 1080, 2160].map((n) => (
                <option value={n} key={n}>
                  {n}p
                </option>
              ))}
            </select>
          </label>
          <label>
            Quality
            <select name="quality" defaultValue={edit.quality}>
              {['small', 'balanced', 'high'].map((s) => (
                <option key={s}>{s}</option>
              ))}
            </select>
          </label>
          <label>
            Audio
            <select name="audio" defaultValue={edit.audio}>
              <option value="stereo">Stereo AAC</option>
              <option value="surround">Keep first audio track</option>
            </select>
          </label>
          <label className="version-subs">
            <input type="checkbox" name="subtitles" defaultChecked={edit.subtitles} />
            Keep embedded subtitles
          </label>
          <div>
            {edit.id && !edit.auto && !edit.forTv && (
              <button type="button" disabled={busy} onClick={() => change()}>
                Remove
              </button>
            )}
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                setEdit(undefined)
                setError('')
              }}
            >
              Cancel
            </button>
            <button disabled={busy} className="primary">
              Save profile
            </button>
          </div>
        </form>
      ) : (
        profiles.data?.profiles
          .filter((p) => p.forMovies)
          .map((p) => (
            <div key={p.id} className="version-line">
              <div>
                <strong>{p.name}</strong>
                <p>{describe(p)}</p>
              </div>
              {writable && <button onClick={() => setEdit(p)}>Edit</button>}
            </div>
          ))
      )}
    </div>
  )
}
