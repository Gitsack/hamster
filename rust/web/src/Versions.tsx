import { useLayoutEffect, useRef, useState, type FormEvent } from 'react'
import { createPortal } from 'react-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Copy as CopiesIcon, Download, Plus, Play, X } from 'lucide-react'
import type { Api } from './api'
import './versions.css'

type Props = { request: Api; writable: boolean; movieId?: string; tv?: boolean }
type Profile = {
  id?: string
  name: string
  label: string
  maxHeight: number
  quality: string
  audio: string
  subtitles: boolean
  counts?: Record<string, number>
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
  path?: string
  encoder?: string
  episode?: Episode
}
type Episode = { id: string; seasonNumber: number; episodeNumber: number; title?: string }
const name = (e: Episode) =>
  'S' + e.seasonNumber + ' E' + e.episodeNumber + (e.title ? ' · ' + e.title : '')
type Movie = {
  id: string
  title: string
  year: number | null
  hasFile: boolean
  downloadedEpisodeCount?: number
}
type Data = { profiles: Profile[]; versions: Copy[]; episodes?: Episode[] }
const preset = {
  name: 'Mobile',
  label: 'Mobile',
  maxHeight: 720,
  quality: 'balanced',
  audio: 'stereo',
  subtitles: true,
  forTv: true,
  forMovies: true,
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
  const dialog = useRef<HTMLDialogElement>(null)
  const title = (props.tv ? 'Episode' : 'Movie') + ' copies'
  useLayoutEffect(() => {
    if (!open) return
    const node = dialog.current!
    node.showModal()
    return () => node.close()
  }, [open])
  return (
    <>
      <button aria-haspopup="dialog" onClick={() => setOpen(true)}>
        <CopiesIcon />
        {title}
      </button>
      {open &&
        createPortal(
          <dialog
            ref={dialog}
            className="workspace versions-dialog"
            aria-label={title}
            onCancel={(event) => {
              event.stopPropagation()
              setOpen(false)
            }}
          >
            <div className="ws-head">
              <strong>{title}</strong>
              <button className="icon" aria-label="Close copies" onClick={() => setOpen(false)}>
                <X />
              </button>
            </div>
            <div className="ws-body">
              <Copies key={props.movieId} {...props} />
            </div>
          </dialog>,
          document.body
        )}
    </>
  )
}
function Copies({ request, writable, movieId, tv }: Props & { movieId: string }) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [playing, setPlaying] = useState('')
  const [scope, setScope] = useState('')
  const [notice, setNotice] = useState('')
  const endpoint = (tv ? 'tvshows/' : 'movies/') + movieId + '/versions'
  const batch = tv && (!scope || scope.startsWith('season-'))
  const q = useQuery({
    queryKey: ['movie-versions', movieId, tv],
    queryFn: ({ signal }) => request<Data>(endpoint, undefined, signal),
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
        (batch
          ? 'Create up to 5 copies of missing episodes with profile '
          : 'Create a copy with profile ') +
          p.label +
          ' next to each original? Encoding can take a while and needs temporary disk space.'
      )
    )
      return
    setBusy(true)
    setError('')
    try {
      setNotice('')
      const data = await request<{ queued: number | boolean }>(endpoint, {
        profileId: p.id,
        ...(tv
          ? batch
            ? { limit: 5, seasonNumber: scope ? Number(scope.slice(7)) : undefined }
            : { episodeId: scope }
          : {}),
      })
      if (batch) setNotice(data.queued + ' episodes queued.')
      await q.refetch()
    } catch (e) {
      setError(message(e))
    } finally {
      setBusy(false)
    }
  }
  const cache = useQueryClient()
  async function change(v: Copy, action: 'unlink' | 'promote' | 'restore') {
    const unlink = action === 'unlink'
    const prompt = unlink
      ? 'Unlink this copy from Hamster? The file stays on disk and will block creating another copy with the same filename.'
      : (action === 'restore'
          ? 'Restore the original as primary?'
          : 'Make this copy the primary file?') +
        ' Both files stay on disk. You can switch back here.'
    if (!v.path || busy || !writable || !window.confirm(prompt + '\n\n' + v.path)) return
    setBusy(true)
    setPlaying('')
    setError('')
    setNotice('')
    try {
      const url = 'versions/' + v.id
      await request(
        unlink ? url : (tv ? endpoint : url) + '/promote',
        {
          versionId: v.id,
          confirm: action,
          path: v.path,
        },
        undefined,
        unlink ? 'DELETE' : 'POST'
      )
      setNotice(
        unlink
          ? 'Copy unlinked. File kept on disk.'
          : action === 'restore'
            ? 'Original restored.'
            : 'Primary file changed.'
      )
      await Promise.all(
        ['movie-versions', 'versionprofiles', 'library'].map((key) =>
          cache.invalidateQueries({ queryKey: [key] })
        )
      )
    } catch (e) {
      setError(message(e))
    } finally {
      setBusy(false)
    }
  }
  const episodes = q.data?.episodes ?? []
  const versions = (q.data?.versions ?? []).filter(
    (v) =>
      !tv ||
      !scope ||
      (batch ? v.episode?.seasonNumber === Number(scope.slice(7)) : v.episode?.id === scope)
  )
  const profiles = q.data?.profiles ?? []
  const swapped = (v: Copy) => v.encoder === 'rust-original'
  const options =
    !batch && versions.some(swapped)
      ? []
      : profiles.filter((p) => batch || !versions.some((v) => v.label === p.label && !v.retry))
  return (
    <section className="movie-versions">
      {error && <p role="alert">{error}</p>}
      {q.isPending && <p>Loading copies…</p>}
      {q.isError && <p role="alert">Couldn’t load copies.</p>}
      {tv && q.data && (
        <select
          aria-label="Episodes"
          value={scope}
          onChange={(e) => {
            setScope(e.target.value)
            setPlaying('')
            setNotice('')
          }}
        >
          <option value="">All episodes on disk</option>
          {[...new Set(episodes.map((e) => e.seasonNumber))].map((n) => (
            <option key={n} value={'season-' + n}>
              Season {n}
            </option>
          ))}
          {episodes.map((e) => (
            <option key={e.id} value={e.id}>
              {name(e)}
            </option>
          ))}
        </select>
      )}
      {notice && <p role="status">{notice}</p>}
      {versions.map((v) => (
        <div key={v.id} className="version-line">
          <div>
            <strong>
              {v.episode ? name(v.episode) + ' · ' : ''}
              {swapped(v) ? 'Original · ' + v.label + ' is primary' : v.label}
            </strong>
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
                aria-label={'Download ' + (swapped(v) ? 'original' : v.label)}
                href={'/api/v1/versions/' + v.id + '/download'}
                download
              >
                <Download />
              </a>
              {writable &&
                v.path &&
                (swapped(v) ? (
                  <button disabled={busy} onClick={() => change(v, 'restore')}>
                    Restore original
                  </button>
                ) : (
                  <>
                    {!versions.some(
                      (other) => other.episode?.id === v.episode?.id && swapped(other)
                    ) && (
                      <button disabled={busy} onClick={() => change(v, 'promote')}>
                        Make primary
                      </button>
                    )}
                    <button disabled={busy} onClick={() => change(v, 'unlink')}>
                      Unlink
                    </button>
                  </>
                ))}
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
              {batch ? 'Queue up to 5' : 'Create copy'}
            </button>
          </div>
        ))}
      {q.data && !versions.length && (!writable || !profiles.length) && (
        <p>
          {writable ? (
            <>
              Create a profile in <a href="#/tools/versions">Versions</a> to get started.
            </>
          ) : (
            'No copies yet.'
          )}
        </p>
      )}
    </section>
  )
}

export default function Versions({ request, writable, movieId, tv: initialTv }: Props) {
  const [tv, setTv] = useState(initialTv ?? false)
  const [notice, setNotice] = useState('')
  async function backfill(p: Profile) {
    if (
      !writable ||
      busy ||
      !window.confirm(
        'Queue up to five movies missing a ' +
          p.label +
          ' copy? Files are encoded one at a time next to each original.'
      )
    )
      return
    setBusy(true)
    setError('')
    setNotice('')
    try {
      const data = await request<{ queued: number }>('versionprofiles/' + p.id + '/backfill', {
        limit: 5,
      })
      setNotice(data.queued + ' movies queued.')
      await profiles.refetch()
      await cache.invalidateQueries({ queryKey: ['movie-versions'] })
    } catch (e) {
      setError(message(e))
    } finally {
      setBusy(false)
    }
  }
  const cache = useQueryClient()
  const [selected, setSelected] = useState(movieId ?? '')
  const [edit, setEdit] = useState<Profile>()
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const movies = useQuery({
    queryKey: ['version-movies', tv],
    queryFn: ({ signal }) => request<Movie[]>(tv ? 'tvshows' : 'movies', undefined, signal),
    enabled: !movieId,
  })
  const profiles = useQuery<{ profiles: Profile[] }>({
    queryKey: ['versionprofiles'],
    refetchInterval: (q) =>
      q.state.data?.profiles.some((p) => p.counts?.encoding || p.counts?.queued) ? 5000 : false,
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
      forMovies: f.has('forMovies'),
      forTv: f.has('forTv'),
    })
  }
  return (
    <div className="versions-view">
      <h2>Video versions</h2>
      <p>
        Make smaller MKV copies with H.264 video. Hamster keeps the original and saves a copy only
        if it’s smaller.
      </p>
      {!movieId && (
        <div className="version-switch">
          <button
            aria-pressed={!tv}
            onClick={() => {
              setTv(false)
              setSelected('')
            }}
          >
            Movies
          </button>
          <button
            aria-pressed={tv}
            onClick={() => {
              setTv(true)
              setSelected('')
            }}
          >
            TV shows
          </button>
        </div>
      )}
      {!movieId && (
        <select
          aria-label={tv ? 'TV show' : 'Movie'}
          value={selected}
          onChange={(e) => setSelected(e.target.value)}
        >
          <option value="">Choose a {tv ? 'show' : 'movie'} on disk</option>
          {movies.data
            ?.filter((m) => (tv ? m.downloadedEpisodeCount : m.hasFile))
            .map((m) => (
              <option key={m.id} value={m.id}>
                {m.title}
                {m.year ? ' (' + m.year + ')' : ''}
              </option>
            ))}
        </select>
      )}
      {movies.isError && <p role="alert">Couldn’t load titles.</p>}
      {selected && (
        <Copies tv={tv} key={selected} movieId={selected} request={request} writable={writable} />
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
      {notice && <p role="status">{notice}</p>}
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
            <input type="checkbox" name="forMovies" defaultChecked={edit.forMovies} />
            Movies
          </label>
          <label className="version-subs">
            <input type="checkbox" name="forTv" defaultChecked={edit.forTv} />
            TV episodes
          </label>
          <label className="version-subs">
            <input type="checkbox" name="subtitles" defaultChecked={edit.subtitles} />
            Keep embedded subtitles
          </label>
          <div>
            {edit.id && !edit.auto && (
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
        profiles.data?.profiles.map((p) => (
          <div key={p.id} className="version-line">
            <div>
              <strong>{p.name}</strong>
              <p>{describe(p)}</p>
              <p>
                {p.forMovies && p.forTv ? 'Movies and TV' : p.forTv ? 'TV' : 'Movies'} ·{' '}
                {p.counts?.ready ?? 0} ready · {(p.counts?.queued ?? 0) + (p.counts?.encoding ?? 0)}{' '}
                pending · {p.counts?.failed ?? 0} failed
              </p>
            </div>
            {writable && p.forMovies && (
              <button disabled={busy} onClick={() => backfill(p)}>
                Backfill movies
              </button>
            )}
            {writable && <button onClick={() => setEdit(p)}>Edit</button>}
          </div>
        ))
      )}
    </div>
  )
}
