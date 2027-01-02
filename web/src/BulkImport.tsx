import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import {
  ArrowLeft,
  Check as CheckIcon,
  CircleAlert,
  FolderSearch,
  RefreshCw,
  Search,
  Undo2,
  X,
} from 'lucide-react'
import type { Api } from './api'
import { ApiError } from './apiError'
import { CatalogCover } from './CatalogCover'
import { formatDate } from './formatDate'
import { fileSize } from './ImportRows'
import { ProviderAlert } from './ProviderAlert'
import {
  applyChange,
  count,
  doubtful,
  episodeCode,
  fileReason,
  nearby,
  openReview,
  outReasons,
  resolved,
  saidFull,
  seasonName,
  sorted,
  stayReasons,
  tick,
  titleReason,
  type Change,
  type Check,
  type CheckFile,
  type CheckTitle,
  type Listed,
  type Option,
  type Question,
  type Review,
  type Summary,
} from './folderCheck'
import './bulk-import.css'

type Props = { request: Api; writable: boolean }
type Past = Summary & {
  createdAt: string
  addedAt: string | null
  movies: number
  episodes: number
  undone: number
  files: number
}
type Overview = {
  roots: { id: string; name: string; path: string; media: string | null }[]
  checks: Past[]
  /** Hamster has a TMDB key. */
  lookup: boolean
}

const PAGE = 100
const message = (error: unknown) => (error instanceof Error ? error.message : String(error))

/** Add a folder that already holds movies and shows. The files stay where they are. */
export default function BulkImport({ request, writable, folder }: Props & { folder?: string }) {
  const [open, setOpen] = useState('')
  return open ? (
    <FolderCheck request={request} writable={writable} id={open} open={setOpen} />
  ) : (
    <Setup request={request} writable={writable} open={setOpen} wanted={folder} />
  )
}

function useHeading() {
  const heading = useRef<HTMLHeadingElement>(null)
  useEffect(() => heading.current?.focus({ preventScroll: true }), [])
  return heading
}

function Setup({
  request,
  writable,
  open,
  wanted = '',
}: Props & { open: (id: string) => void; wanted?: string }) {
  const [root, setRoot] = useState(wanted)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const list = useQuery({
    queryKey: ['folder-checks'],
    queryFn: ({ signal }) => request<Overview>('imports/folders', undefined, signal),
    staleTime: 0,
  })
  const known = list.data?.roots.some((row) => row.id === root)
  const folder = known ? root : list.data?.roots.length === 1 ? list.data.roots[0].id : ''
  async function start() {
    setBusy(true)
    setError('')
    try {
      open((await request<{ id: string }>('imports/folders', { rootId: folder })).id)
    } catch (e) {
      setError(message(e))
      setBusy(false)
    }
  }
  return (
    <section className="import-file intake">
      <h2>Add a whole folder</h2>
      <p>
        For movies and shows you already have. Hamster links the files where they are. Nothing is
        moved, renamed, copied or downloaded, and you see every match before it is added.
      </p>
      {list.error && <p role="alert">{list.error.message}</p>}
      {list.data && !list.data.roots.length ? (
        <p>
          Add a library folder for movies or TV shows in <a href="#/tools/media">Settings</a> first.
        </p>
      ) : (
        <form
          className="intake-setup"
          onSubmit={(e) => {
            e.preventDefault()
            void start()
          }}
        >
          <label>
            Library folder
            <select required value={folder} onChange={(e) => setRoot(e.target.value)}>
              <option value="" disabled>
                {list.isPending ? 'Loading folders…' : 'Choose a folder…'}
              </option>
              {list.data?.roots.map((row) => (
                <option key={row.id} value={row.id}>
                  {row.name} · {row.path}
                </option>
              ))}
            </select>
          </label>
          <button className="primary" disabled={!writable || !folder || busy}>
            <FolderSearch />
            {busy ? 'Starting…' : 'Check folder'}
          </button>
        </form>
      )}
      {error && <p role="alert">{error}</p>}
      {list.data && !list.data.lookup && <NoKey />}
      <p>
        Checking changes nothing. Titles and years are looked up on TMDB. File names and paths stay
        on this server.
      </p>
      {!!list.data?.checks.length && (
        <>
          <h3>Earlier checks</h3>
          <ul className="intake-rows intake-past">
            {list.data.checks.map((check) => (
              <li key={check.id}>
                <span>
                  <strong>{check.root}</strong>
                  <small>
                    {formatDate(check.addedAt ?? check.createdAt)} · {pastState(check)}
                  </small>
                </span>
                <button type="button" onClick={() => open(check.id)}>
                  {check.phase === 'added' ? 'View' : 'Continue'}
                  <span className="sr"> {check.root}</span>
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  )
}

function pastState(check: Past) {
  if (check.interrupted) return check.offline ? 'Paused, storage away' : 'Interrupted'
  if (check.phase === 'review') return 'Not added yet'
  if (check.phase !== 'added') return 'Working…'
  const parts = []
  if (check.movies) parts.push(count(check.movies, 'movie'))
  if (check.episodes) parts.push(count(check.episodes, 'episode'))
  const added = parts.length ? parts.join(' and ') + ' added' : ''
  const undone = check.undone ? count(check.undone, 'file') + ' undone' : ''
  return [added, undone].filter(Boolean).join(', ') || 'Nothing added'
}

function NoKey() {
  return (
    <p className="intake-why">
      <CircleAlert aria-hidden />
      <span>
        Without a TMDB key only titles already in your library are matched. Add one in{' '}
        <a href="#/tools/media">Settings → Media → Libraries</a>.
      </span>
    </p>
  )
}

const busyPhases = ['scanning', 'matching', 'adding', 'undoing']

function FolderCheck({
  request,
  writable,
  id,
  open,
}: Props & { id: string; open: (id: string) => void }) {
  const cache = useQueryClient()
  const queryKey = ['folder-check', id]
  const path = 'imports/folders/' + id
  const [error, setError] = useState('')
  const check = useQuery({
    queryKey,
    queryFn: async ({ signal }) => {
      const found = await request<Check>(path, undefined, signal)
      return found.phase === 'review' || found.phase === 'added'
        ? openReview(found, cache.getQueryData<Review>(queryKey))
        : found
    },
    staleTime: 0,
    refetchOnWindowFocus: false,
    refetchInterval: ({ state }) =>
      state.data && busyPhases.includes(state.data.phase) && !state.data.interrupted ? 800 : false,
  })
  const phase = check.data?.phase
  /** Missing lookups were tried again, so say if that did not help. */
  const [retried, setRetried] = useState(false)
  /** The open undo dialog, with the reason if the server refused an older summary. */
  const [undo, setUndo] = useState<{ notice: string } | null>(null)
  useEffect(() => {
    if (phase === 'added') void cache.invalidateQueries({ queryKey: ['library'] })
    // Someone else confirmed an undo first.
    if (phase === 'undoing') setUndo(null)
  }, [phase, cache])

  async function act(action: string, body: object = {}, method?: string) {
    setError('')
    try {
      await request(path + action, body, undefined, method)
      if (method === 'DELETE') return open('')
    } catch (e) {
      setError(message(e))
    }
    await check.refetch()
  }

  /** Ends an addition that has added nothing. If it has by now, look at that first. */
  async function cancel() {
    setError('')
    try {
      await request(path + '/undo', {})
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) setUndo({ notice: message(e) })
      else setError(message(e))
    }
    await check.refetch()
  }

  /** An undo without a saved confirmation. It ends here, and the rest needs a new one. */
  async function lookAgain() {
    setError('')
    try {
      await request(path + '/continue', {})
      await check.refetch()
      setUndo({ notice: '' })
    } catch (e) {
      setError(message(e))
      await check.refetch()
    }
  }

  /** A new check of the same folder. It replaces an open one. */
  async function restart() {
    setError('')
    try {
      await again()
    } catch (e) {
      setError(message(e))
    }
  }
  async function again() {
    const overview = await request<Overview>('imports/folders')
    const root = overview.roots.find((row) => row.path === check.data?.path)
    if (!root) return open('')
    open((await request<{ id: string }>('imports/folders', { rootId: root.id })).id)
  }

  const data = check.data
  const review =
    data && (data.phase === 'review' || data.phase === 'added') ? (data as Review) : null
  return (
    <section className="import-file intake">
      <button type="button" className="import-back" onClick={() => open('')}>
        <ArrowLeft />
        All folders
      </button>
      {check.error && !data && (
        <p role="alert">
          {check.error.message}{' '}
          <button type="button" onClick={() => void check.refetch()}>
            Try again
          </button>
        </p>
      )}
      {!data && !check.error && <p role="status">Loading…</p>}
      {data && !review && (
        <Working
          key={data.phase}
          check={data}
          act={act}
          again={restart}
          undo={() => setUndo({ notice: '' })}
          cancel={cancel}
          lookAgain={lookAgain}
          writable={writable}
        />
      )}
      {review?.phase === 'review' && (
        <ReviewPage
          request={request}
          writable={writable}
          review={review}
          act={act}
          retried={retried}
          again={() => {
            setRetried(true)
            void act('/continue')
          }}
          update={(change) =>
            cache.setQueryData<Review>(queryKey, (now) => now && change(now as Review))
          }
          reload={() => void check.refetch()}
        />
      )}
      {review?.phase === 'added' && (
        <Result
          request={request}
          writable={writable}
          review={review}
          again={again}
          undo={() => setUndo({ notice: '' })}
        />
      )}
      {undo && (phase === 'adding' || phase === 'added') && (
        <Undo
          request={request}
          id={id}
          first={undo.notice}
          changed={() => void check.refetch()}
          close={() => setUndo(null)}
          done={async () => {
            setError('')
            await check.refetch()
            setUndo(null)
          }}
        />
      )}
      {error && <p role="alert">{error}</p>}
    </section>
  )
}

type Act = (action: string, body?: object, method?: string) => Promise<void>

function Working({
  check,
  act,
  again,
  undo,
  cancel,
  lookAgain,
  writable,
}: {
  check: Check
  act: Act
  again: () => Promise<void>
  undo: () => void
  cancel: () => Promise<void>
  lookAgain: () => Promise<void>
  writable: boolean
}) {
  const heading = useHeading()
  const { progress } = check
  const [text, done, all] = {
    scanning: ['Reading the folder', 0, 0],
    matching: ['Looking up titles', progress?.lookedUp ?? 0, progress?.titles ?? 0],
    adding: ['Adding files', progress?.done ?? 0, (progress?.done ?? 0) + (progress?.queued ?? 0)],
    undoing: ['Undoing', 0, 0],
  }[check.phase as 'scanning']! as [string, number, number]
  const adding = check.phase === 'adding' || check.phase === 'undoing'
  // It ended with an error although the storage is there, so files may be missing.
  const incomplete =
    check.interrupted && check.phase === 'scanning' && !check.offline && !!check.error
  return (
    <>
      <h2 ref={heading} tabIndex={-1}>
        {(check.interrupted
          ? check.offline || check.phase === 'adding'
            ? 'Paused'
            : incomplete
              ? 'Check incomplete'
              : 'Interrupted'
          : text) +
          ': ' +
          check.root}
      </h2>
      {check.interrupted ? (
        <p role="alert">{check.error ?? 'Hamster stopped before this was finished.'}</p>
      ) : (
        <progress aria-label={text} value={all ? done : undefined} max={all || undefined} />
      )}
      <p role="status">
        {all
          ? `${done.toLocaleString()} of ${all.toLocaleString()}${check.phase === 'adding' ? ' files done' : ''}`
          : count(progress?.files ?? 0, 'file') + ' found'}
      </p>
      {check.unconfirmed ? (
        <p>
          An older version started this undo and did not save what was confirmed. What it undid
          stays undone. The rest stays in your library until you confirm a new summary.
        </p>
      ) : check.interrupted && check.offline ? (
        <Recovery check={check} />
      ) : incomplete ? (
        <ul className="intake-facts">
          <li>
            <strong>Is the entry back?</strong> Select <strong>Continue</strong>. Hamster goes on
            from where it stopped.
          </li>
          <li>
            <strong>Did you rename or delete it?</strong> Select{' '}
            <strong>Check again from the start</strong>. That begins a new check and changes nothing
            in your library.
          </li>
          <li>
            <strong>Neither?</strong> A share below <code>{check.path}</code> may be disconnected.
            Reconnect it first.
          </li>
        </ul>
      ) : check.interrupted && check.phase === 'adding' && progress?.failed ? (
        <p>
          {count(progress.failed, 'changed file')} left out. Hamster never links a file you did not
          review. Continue with the {count(progress.queued, 'other file')}, then select{' '}
          <strong>Check folder again</strong> to review the changed ones.
        </p>
      ) : (
        <p>
          {check.interrupted
            ? 'Everything done so far is kept.'
            : 'You can leave this page. Come back to it under Earlier checks.'}
        </p>
      )}
      <div className="import-buttons intake-start">
        {check.unconfirmed && (
          <button className="primary" disabled={!writable} onClick={() => void lookAgain()}>
            <Undo2 />
            Review what is left…
          </button>
        )}
        {check.interrupted && !check.unconfirmed && (
          <button className="primary" disabled={!writable} onClick={() => void act('/continue')}>
            <RefreshCw />
            Continue
          </button>
        )}
        {incomplete && (
          <button disabled={!writable} onClick={() => void again()}>
            Check again from the start
          </button>
        )}
        {!adding && (
          <button disabled={!writable} onClick={() => void act('', {}, 'DELETE')}>
            Discard
          </button>
        )}
        {check.interrupted && check.phase === 'adding' && (
          <button disabled={!writable} onClick={() => (progress?.added ? undo() : void cancel())}>
            <Undo2 />
            {progress?.added ? 'Undo what was added…' : 'Cancel this addition'}
          </button>
        )}
      </div>
    </>
  )
}

/** What to do when the share is gone. */
function Recovery({ check }: { check: Check }) {
  const adding = check.phase === 'adding'
  return (
    <ol className="intake-facts">
      <li>
        Reconnect the storage of <code>{check.path}</code> and make sure your files show up there.
        Do not copy anything into the folder while it is away.
      </li>
      <li>
        Select <strong>Continue</strong>.{' '}
        {adding
          ? 'Hamster goes on with the files that are left. Each one must be the same file you reviewed, and none is added twice.'
          : 'Hamster goes on from where it stopped.'}
      </li>
      <li>
        If you moved or deleted the files yourself,{' '}
        {!adding
          ? 'discard this check'
          : check.progress?.added
            ? 'undo what was added'
            : 'cancel this addition'}{' '}
        and check the folder again. Hamster never links a file that replaced a reviewed one.
      </li>
    </ol>
  )
}

type Choose = {
  title: (
    title: CheckTitle,
    body: { title?: Option; leaveOut?: boolean; sameAs?: string; unsure?: boolean }
  ) => Promise<void>
  files: (ids: string[], selected: boolean) => Promise<void>
  number: (file: CheckFile, season: number, episode: number) => Promise<void>
}

function ReviewPage({
  request,
  writable,
  review,
  act,
  retried,
  again,
  update,
  reload,
}: Props & {
  review: Review
  act: Act
  retried: boolean
  again: () => void
  update: (change: (review: Review) => Review) => void
  reload: () => void
}) {
  const heading = useHeading()
  const [confirm, setConfirm] = useState(false)
  const [error, setError] = useState('')
  const [pending, setPending] = useState(0)
  // One change at a time, so that a late answer never hides a newer one.
  const queue = useRef<Promise<unknown>>(Promise.resolve())
  const list = sorted(review)
  const { totals } = review
  const failed = review.titles.filter((title) => title.error).length
  const questions = list.titles.length + list.files.length + list.maybe.length
  const doubt = doubtful(review)
  const [maybe, setMaybe] = useState(list.maybe.length <= 3)

  function patch(path: string, body: object) {
    setError('')
    setPending((n) => n + 1)
    const run = queue.current.then(async () => {
      try {
        const change = await request<Change>(
          'imports/folders/' + review.id + path,
          body,
          undefined,
          'PATCH'
        )
        update((now) => applyChange(now, change))
      } catch (e) {
        setError(message(e))
        reload()
      } finally {
        setPending((n) => n - 1)
      }
    })
    queue.current = run
    return run
  }
  const choose: Choose = {
    title: (title, body) => patch('/titles/' + title.id, body),
    files: async (ids, selected) => {
      update((now) => tick(now, ids, selected))
      for (let i = 0; i < ids.length; i += 4000)
        await patch('/files', { ids: ids.slice(i, i + 4000), selected })
    },
    number: (file, season, episode) => patch('/files', { ids: [file.id], season, episode }),
  }
  const parts = [
    ['choice', 'Your choice', questions],
    ['movies', 'Movies', list.movies.length],
    ['shows', 'TV shows', list.shows.length],
    ['out', 'Left out', list.out.length],
  ] as const
  return (
    <>
      <header className="intake-head">
        <div>
          <h2 ref={heading} tabIndex={-1}>
            Review {review.root}
          </h2>
          <p>
            {count(totals.files, 'new file')} in <code>{review.path}</code>
            {!!review.registered &&
              ` · ${count(review.registered, 'file')} already in your library`}
          </p>
        </div>
        <button disabled={!writable} onClick={() => void act('', {}, 'DELETE')}>
          Discard
        </button>
      </header>
      {review.partial && (
        <p className="intake-why">
          <CircleAlert aria-hidden />
          The folder is too large for one check, or part of it could not be read. Add these files,
          then check it again.
        </p>
      )}
      {review.lookup === false && <NoKey />}
      {!!doubt.all && (
        <Doubt
          {...{ doubt, failed, retried, again }}
          // An answer that is still being saved would be refused once the check runs again.
          writable={writable && !pending}
          match={() => {
            setMaybe(true)
            // It may be drawn only now.
            requestAnimationFrame(() => {
              const target = document.getElementById('intake-maybe')
              target?.focus({ preventScroll: true })
              target?.scrollIntoView({ block: 'start' })
            })
          }}
        />
      )}
      {!!failed && !doubt.all && (
        <p className="intake-why">
          <CircleAlert aria-hidden />
          <span>{count(failed, 'title')} could not be looked up.</span>
          <button type="button" disabled={!writable || !!pending} onClick={again}>
            <RefreshCw />
            Look up again
          </button>
        </p>
      )}
      {!totals.files && (
        <div className="import-empty">
          <CheckIcon />
          {review.unproven
            ? `No movies or episodes found in ${review.path}. Check that its storage is connected.`
            : 'Nothing new in this folder.'}
        </div>
      )}
      {!!totals.files && (
        <nav className="intake-jump" aria-label="Parts of this review">
          {parts
            .filter(([, , n]) => n)
            .map(([key, label, n]) => (
              <button
                type="button"
                key={key}
                onClick={() => {
                  const target = document.getElementById('intake-' + key)
                  target?.focus({ preventScroll: true })
                  target?.scrollIntoView({ block: 'start' })
                }}
              >
                {label} <b>{n.toLocaleString()}</b>
              </button>
            ))}
        </nav>
      )}
      {!!questions && (
        <Part
          name="choice"
          title="Your choice"
          text="These are left out until you decide. Nothing here is guessed."
        >
          <Paged items={list.titles}>
            {(question) => (
              <TitleQuestion
                key={question.key}
                request={request}
                writable={writable}
                question={question}
                choose={choose}
              />
            )}
          </Paged>
          <Paged items={list.files}>
            {(question) => (
              <FileQuestion
                key={question.key}
                request={request}
                writable={writable}
                question={question}
                choose={choose}
              />
            )}
          </Paged>
          {!!list.maybe.length && (
            <Maybe items={list.maybe} open={maybe} toggle={() => setMaybe(!maybe)}>
              {(question) => (
                <FileQuestion
                  key={question.key}
                  request={request}
                  writable={writable}
                  question={question}
                  listed={review.listed}
                  choose={choose}
                />
              )}
            </Maybe>
          )}
        </Part>
      )}
      {!!list.movies.length && (
        <Part
          name="movies"
          title="Movies"
          text="Name and year fit exactly one movie."
          files={list.movies.flatMap((movie) => movie.files)}
          choose={writable ? choose : undefined}
        >
          <Paged items={list.movies}>
            {(movie) => (
              <MovieRow
                key={movie.key}
                request={request}
                writable={writable}
                movie={movie}
                choose={choose}
              />
            )}
          </Paged>
        </Part>
      )}
      {!!list.shows.length && (
        <Part
          name="shows"
          title="TV shows"
          text="Only episodes with a file are added. Hamster does not look for the missing ones."
          files={list.shows.flatMap((show) => show.files)}
          choose={writable ? choose : undefined}
        >
          <Paged items={list.shows}>
            {(show) => (
              <ShowCard
                key={show.key}
                request={request}
                writable={writable}
                show={show}
                more={list.files.filter((question) => question.title.id === show.title.id).length}
                choose={choose}
              />
            )}
          </Paged>
        </Part>
      )}
      {!!list.out.length && (
        <Part name="out" title="Left out" text="These files stay as they are.">
          <div className="intake-rows">
            <Paged items={list.out}>
              {(file) => {
                const title = review.titles.find((row) => row.id === file.titleId)
                return (
                  <div className="intake-out" key={file.id}>
                    <strong>{outReasons[file.reason ?? ''] ?? 'Cannot be added'}</strong>
                    <code>{file.path}</code>
                    {file.detail && (
                      <small>
                        {file.reason === 'other_folder'
                          ? 'Library folder: '
                          : file.reason === 'same_file'
                            ? 'Same as: '
                            : 'In your library: '}
                        {file.detail}
                      </small>
                    )}
                    {title && saidFull(file, title) && <Said {...{ writable, title, choose }} />}
                  </div>
                )
              }}
            </Paged>
          </div>
        </Part>
      )}
      {!!totals.files && (
        <div className="intake-bar">
          <p role="status">
            <strong>{pending ? 'Saving…' : count(totals.selected, 'file') + ' to add'}</strong>
            <small>
              {totals.open
                ? count(totals.open, 'open question') + ', left out for now'
                : 'No open questions'}
            </small>
          </p>
          <button
            className="primary"
            disabled={!writable || !!pending || !totals.selected}
            onClick={() => setConfirm(true)}
          >
            Review and add
          </button>
        </div>
      )}
      {error && <p role="alert">{error}</p>}
      {confirm && (
        <Confirm
          review={review}
          close={() => setConfirm(false)}
          add={async (mounted) => {
            await act('/add', { revision: review.revision, mounted })
            setConfirm(false)
          }}
        />
      )}
    </>
  )
}

function Part({
  name,
  title,
  text,
  files,
  choose,
  children,
}: {
  name: string
  title: string
  text: string
  files?: CheckFile[]
  choose?: Choose
  children: ReactNode
}) {
  const selected = files?.filter((file) => file.selected).length ?? 0
  return (
    <section className="intake-part">
      <header>
        <h3 id={'intake-' + name} tabIndex={-1}>
          {title}
        </h3>
        {files && choose && (
          <button
            type="button"
            className="intake-link"
            onClick={() =>
              void choose.files(
                files.map((file) => file.id),
                selected < files.length
              )
            }
          >
            {selected < files.length ? 'Select all' : 'Select none'}
            <span className="sr"> {title}</span>
          </button>
        )}
      </header>
      <p>{text}</p>
      {children}
    </section>
  )
}

function Paged<T>({ items, children }: { items: T[]; children: (item: T) => ReactNode }) {
  const [shown, setShown] = useState(PAGE)
  return (
    <>
      {items.slice(0, shown).map(children)}
      {items.length > shown && (
        <button type="button" className="intake-more" onClick={() => setShown(shown + PAGE)}>
          Show {Math.min(PAGE, items.length - shown)} more of {items.length.toLocaleString()}
        </button>
      )}
    </>
  )
}

const optionKey = (option?: Option | null) => option && (option.providerId ?? option.title)
const label = (option: { title: string; year?: number | null }) =>
  option.title + (option.year ? ' (' + option.year + ')' : '')
const matchName = (title: CheckTitle) =>
  label(title.choice ?? { title: title.name, year: title.year })

function Name({ of }: { of: { title: string; year?: number | null } }) {
  return (
    <strong>
      {of.title} {of.year && <span>{of.year}</span>}
    </strong>
  )
}

/** Candidates, a search and "leave out" for one movie or show. */
function Picker({
  request,
  writable,
  title,
  choose,
  done,
}: Props & { title: CheckTitle; choose: Choose; done?: () => void }) {
  const [busy, setBusy] = useState(false)
  const [find, setFind] = useState(!title.options.length)
  const [term, setTerm] = useState(title.name)
  const [submitted, setSubmitted] = useState('')
  const one = title.section === 'movies' ? 'movie' : 'show'
  const search = useQuery({
    queryKey: ['title-lookup', title.section, submitted],
    enabled: !!submitted,
    staleTime: 5 * 60_000,
    refetchOnWindowFocus: false,
    queryFn: ({ signal }) =>
      request<Option[]>(
        `discovery/search?kind=${title.section}&q=${encodeURIComponent(submitted)}`,
        undefined,
        signal
      ),
  })
  const known = new Set(title.options.map(optionKey))
  const extra =
    resolved(title) && title.choice && !known.has(optionKey(title.choice)) ? [title.choice] : []
  const options = [
    ...extra,
    ...title.options,
    ...(submitted ? (search.data ?? []) : []).filter(
      (hit) => !known.has(optionKey(hit)) && optionKey(hit) !== optionKey(extra[0])
    ),
  ]
  async function pick(body: { title?: Option; leaveOut?: boolean }) {
    setBusy(true)
    await choose.title(title, body)
    setBusy(false)
    done?.()
  }
  return (
    <fieldset className="intake-options" disabled={!writable || busy}>
      <legend className="sr">Which {one} is it?</legend>
      {options.map((option) => {
        const chosen = resolved(title) && optionKey(option) === optionKey(title.choice)
        return (
          <button
            type="button"
            className="intake-option"
            key={optionKey(option)}
            aria-pressed={chosen}
            onClick={() =>
              void pick(
                chosen && title.state === 'chosen'
                  ? {}
                  : {
                      title: {
                        title: option.title,
                        year: option.year,
                        providerId: option.providerId,
                        image: option.image,
                        overview: option.overview,
                      },
                    }
              )
            }
          >
            <CatalogCover section={title.section} src={option.image} />
            <span className="intake-name">
              <Name of={option} />
              {option.overview && <small className="intake-overview">{option.overview}</small>}
            </span>
            {chosen && <CheckIcon aria-hidden />}
          </button>
        )
      })}
      {find ? (
        <div className="new-title-search">
          <input
            type="search"
            aria-label={`Search TMDB for the ${one} of ${title.name || 'this file'}`}
            placeholder={`Find the ${one}…`}
            value={term}
            onChange={(e) => setTerm(e.target.value)}
            onKeyDown={(e) => {
              if (e.key !== 'Enter') return
              e.preventDefault()
              setSubmitted(term.trim())
            }}
          />
          <button type="button" disabled={!term.trim()} onClick={() => setSubmitted(term.trim())}>
            <Search aria-hidden />
            Search
          </button>
        </div>
      ) : null}
      {find && submitted && (
        <small aria-live="polite">
          {search.isFetching
            ? 'Searching TMDB…'
            : search.data && !search.data.length
              ? 'No match on TMDB. Try fewer words.'
              : ''}
        </small>
      )}
      <ProviderAlert error={search.error} retry={() => void search.refetch()} />
      <div className="import-buttons intake-start">
        {!find && (
          <button type="button" onClick={() => setFind(true)}>
            <Search aria-hidden />
            Another {one}
          </button>
        )}
        <button
          type="button"
          aria-pressed={title.state === 'out'}
          onClick={() => void pick({ leaveOut: title.state !== 'out' })}
        >
          Leave out
        </button>
      </div>
    </fieldset>
  )
}

function Why({ done, children }: { done?: boolean; children: ReactNode }) {
  return (
    <p className="intake-why" data-done={done || undefined}>
      {done ? <CheckIcon aria-hidden /> : <CircleAlert aria-hidden />}
      <span>{children}</span>
    </p>
  )
}

function Paths({ files }: { files: CheckFile[] }) {
  const [all, setAll] = useState(false)
  const shown = all ? files : files.slice(0, 3)
  return (
    <ul className="intake-paths">
      {shown.map((file) => (
        <li key={file.id}>
          <code>{file.path}</code> <small>{fileSize(file.size)}</small>
        </li>
      ))}
      {files.length > shown.length && (
        <li>
          <button type="button" className="intake-link" onClick={() => setAll(true)}>
            {count(files.length - shown.length, 'more file')}
          </button>
        </li>
      )}
    </ul>
  )
}

function TitleQuestion({
  question: { title, files },
  ...props
}: Props & { question: Question; choose: Choose }) {
  const movie = title.section === 'movies'
  const name = title.name ? label({ title: title.name, year: title.year }) : files[0].path
  return (
    <article className="intake-ask" aria-label={name}>
      <h4>
        {name} <span>{movie ? 'Movie' : 'TV show · ' + count(files.length, 'file')}</span>
      </h4>
      <Paths files={files} />
      {resolved(title) ? (
        <Why done>
          {movie ? `Will be added as ${matchName(title)}.` : `Matched to ${matchName(title)}.`}
        </Why>
      ) : (
        <Why done={title.state === 'out'}>{titleReason(title)}</Why>
      )}
      <Picker {...props} title={title} />
    </article>
  )
}

/** One file with a doubt, or several files for the same movie or episode. */
function FileQuestion({
  request,
  writable,
  question: { title, files },
  listed,
  choose,
}: Props & {
  question: Question
  listed?: Listed[]
  choose: Choose
}) {
  const [file] = files
  const code = episodeCode(file)
  const show = title.section === 'tvshows'
  const answered = files.some((f) => f.selected)
  const name = [matchName(title), code].filter(Boolean).join(' · ')
  const place = [code && seasonName(file.season), file.episodeTitle].filter(Boolean).join(' · ')
  const known = title.libraryTitle ?? name
  const sameName = file.reason === 'imdb_entry' || file.reason === 'imdb_duplicate'
  const entry = title.libraryId && (
    <small>
      <a href={'#/movies/' + title.libraryId}>Open the movie in your library</a>
    </small>
  )
  return (
    <article className="intake-ask" aria-label={name}>
      <h4>
        {name} <span>{show ? place : 'Movie'}</span>
      </h4>
      {title.conflict && (
        <Conflict {...{ request, writable, title, choose }} files={files} answered={answered} />
      )}
      {saidFull(file, title) ? (
        <>
          <Paths files={files} />
          <Why done>
            {known} already has a file in your library, so{' '}
            {files.length > 1 ? 'these files are' : 'this file is'} left out.
          </Why>
          {file.detail && (
            <small>
              In your library: <code>{file.detail}</code>
            </small>
          )}
        </>
      ) : title.near ? (
        <>
          {files.length === 1 && <Paths files={files} />}
          <Why done={answered}>
            {files.length > 1 && 'More than one file for this movie. '}
            {fileReason(file, title)}
          </Why>
          <NearMovies {...{ writable, title, files, listed, name, choose }} />
        </>
      ) : files.length > 1 ? (
        <>
          <Why done={answered}>
            {show
              ? 'More than one file for this episode. Choose one.'
              : 'More than one file for this movie. Choose one.'}
          </Why>
          {sameName && <Why done={answered}>{fileReason(file)}</Why>}
          {sameName && entry}
          <fieldset className="intake-options" disabled={!writable}>
            <legend className="sr">Which file should be added?</legend>
            {files.map((f) => (
              <button
                type="button"
                className="intake-option"
                key={f.id}
                aria-pressed={f.selected}
                onClick={() => void choose.files([f.id], !f.selected)}
              >
                <span className="intake-name">
                  <code>{f.path}</code>
                  <small>{fileSize(f.size)}</small>
                </span>
                {f.selected && <CheckIcon aria-hidden />}
              </button>
            ))}
          </fieldset>
          <small>
            {answered
              ? 'The other files stay on disk and out of your library.'
              : 'None is added until you choose.'}
          </small>
        </>
      ) : (
        <>
          <Paths files={files} />
          {fileReason(file) && <Why done={file.selected}>{fileReason(file)}</Why>}
          {sameName && entry}
          {show && (!file.selectable || file.reason === 'guessed_number') && (
            <EpisodeSelect writable={writable} title={title} file={file} choose={choose} />
          )}
          {file.selectable && (
            <label className="intake-tick">
              <input
                type="checkbox"
                disabled={!writable}
                checked={file.selected}
                onChange={(e) => void choose.files([file.id], e.target.checked)}
              />
              {title.choice?.sameAs || (title.conflict && title.libraryTitle)
                ? `Add to ${known} in your library`
                : `Add as ${name}`}
            </label>
          )}
        </>
      )}
      {title.choice?.sameAs && <Said {...{ writable, title, choose }} />}
    </article>
  )
}

function Said({
  writable,
  title,
  choose,
}: {
  writable: boolean
  title: CheckTitle
  choose: Choose
}) {
  return (
    <p className="intake-said">
      You said that this is {title.libraryTitle ?? matchName(title)} in your library.
      <button
        type="button"
        className="intake-link"
        disabled={!writable}
        onClick={() => void choose.title(title, { unsure: true })}
      >
        Change
      </button>
    </p>
  )
}

/** TMDB contradicts what an administrator said. Its answer counts, but the file waits. */
function Conflict({
  title,
  files,
  answered,
  choose,
  ...props
}: Props & { title: CheckTitle; files: CheckFile[]; answered: boolean; choose: Choose }) {
  const [change, setChange] = useState(false)
  const own = files.find((file) => file.titleId === title.id)
  const film = title.libraryTitle
    ? `${title.libraryTitle} in your library`
    : `${matchName(title)}, which is not in your library yet`
  return (
    <>
      <Why done={answered}>
        <strong>TMDB contradicts your answer.</strong> You said that{' '}
        {files.length > 1 && own ? <code>{own.path}</code> : 'this file'} is {title.conflict}. By
        its IMDb ID, this match is {film}.
      </Why>
      {!answered && (
        <ul className="intake-facts">
          <li>Your answer is not used. Nothing was added, and no request changed.</li>
          <li>
            <strong>Is TMDB right?</strong> Select the file below. It is added as {film}.
          </li>
          <li>
            <strong>Is the match wrong?</strong> Choose another movie for this file.
          </li>
          <li>
            <strong>Not sure?</strong> Leave it open. The file stays out of your library.
          </li>
        </ul>
      )}
      <div className="import-buttons intake-start">
        <button
          type="button"
          aria-expanded={change}
          disabled={!props.writable}
          onClick={() => setChange(!change)}
        >
          <Search aria-hidden />
          Choose another movie
        </button>
      </div>
      {change && <Picker {...props} title={title} choose={choose} done={() => setChange(false)} />}
    </>
  )
}

/** The same film under another title, or a new one? Leaving it open is fine too. */
function NearMovies({
  writable,
  title,
  files,
  listed,
  name,
  choose,
}: {
  writable: boolean
  title: CheckTitle
  files: CheckFile[]
  listed?: Listed[]
  name: string
  choose: Choose
}) {
  const [all, setAll] = useState(false)
  const near = nearby(title, listed)
  const shown = all || near.length <= 6 ? near : near.slice(0, 5)
  return (
    <fieldset className="intake-options" disabled={!writable}>
      <legend>Is it one of these? You can leave this open.</legend>
      {shown.map((movie) => (
        <div className="intake-near" key={movie.id}>
          <button
            type="button"
            className="intake-option"
            disabled={!!movie.elsewhere && !movie.hasFile}
            onClick={() => void choose.title(title, { sameAs: movie.id })}
          >
            <span className="intake-name">
              <span>Yes, it is {label(movie)}</span>
              <small>
                {movie.hasFile
                  ? 'It already has a file in your library, so this file is left out.'
                  : movie.elsewhere
                    ? `It belongs to the library folder ${movie.elsewhere}, so this file cannot be added to it.`
                    : movie.downloading
                      ? 'A download for it is running and will go on.'
                      : movie.requested
                        ? 'Adds the file to it and fulfills its request.'
                        : 'Adds the file to it.'}
              </small>
            </span>
          </button>
          <a href={'#/movies/' + movie.id}>
            Open<span className="sr"> {label(movie)} in your library</span>
          </a>
        </div>
      ))}
      {near.length > shown.length && (
        <button type="button" className="intake-link" onClick={() => setAll(true)}>
          Show {near.length - shown.length} more
        </button>
      )}
      {files.map((file) => (
        <button
          type="button"
          className="intake-option"
          key={file.id}
          aria-pressed={file.selected}
          onClick={() =>
            void (file.selected
              ? choose.title(title, { unsure: true })
              : choose.files([file.id], true))
          }
        >
          <span className="intake-name">
            <span>No, it is another film</span>
            {files.length > 1 && <code>{file.path}</code>}
            <small>
              Adds {files.length > 1 ? 'this file' : name} as a new movie. No request is cancelled.
            </small>
          </span>
          {file.selected && <CheckIcon aria-hidden />}
        </button>
      ))}
    </fieldset>
  )
}

/** What hinges on IDs that TMDB did not tell, with one way to settle all of it. */
function Doubt({
  doubt,
  failed,
  retried,
  writable,
  again,
  match,
}: {
  doubt: ReturnType<typeof doubtful>
  /** Titles that could not be looked up at all. */
  failed: number
  retried: boolean
  writable: boolean
  again: () => void
  match: () => void
}) {
  const heading = useId()
  const [list, setList] = useState(false)
  const { near, all, wanted } = doubt
  const retry = doubt.again + failed
  return (
    <section className="intake-doubt" aria-labelledby={heading}>
      <h3 id={heading}>
        {near
          ? count(near, 'movie') + ' may already be in your library'
          : count(all, 'movie') + ' cannot be told apart'}
      </h3>
      <p>
        {near
          ? 'Your import lists may have added the same films under other titles. '
          : 'Your library has films with the same title and year. '}
        {doubt.again
          ? 'The IMDb ID would tell, but TMDB did not answer.'
          : 'The IMDb ID would tell, but TMDB does not know it.'}{' '}
        Hamster does not guess, so these files are left out until this is clear.
        {!!failed && ` ${count(failed, 'more title')} could not be looked up at all.`}
      </p>
      {!!retry && retried && (
        <p role="status">
          <strong>Checked again. TMDB still did not answer for {count(retry, 'title')}.</strong> Try
          again later. You can add the other files now.
        </p>
      )}
      {(!!retry || !!near) && (
        <div className="import-buttons intake-start">
          {!!retry && (
            <button type="button" className="primary" disabled={!writable} onClick={again}>
              <RefreshCw />
              Check again
            </button>
          )}
          {!!near && (
            <button type="button" className={retry ? 'intake-link' : ''} onClick={match}>
              Match by hand
            </button>
          )}
        </div>
      )}
      {!!retry && (
        <small>
          Checking again changes nothing in your library. Your answers stay, and you are told if
          TMDB contradicts one.
        </small>
      )}
      {!!wanted.length && (
        <>
          <Why>
            <strong>Requests stay open and can still download.</strong>{' '}
            {count(wanted.length, 'movie')} that could be among these{' '}
            {wanted.length === 1 ? 'is' : 'are'} requested. Hamster may download{' '}
            {wanted.length === 1 ? 'it' : 'them'} at any time, even if you have the file. To prevent
            that, open the movie and cancel its request.{' '}
            <button
              type="button"
              className="intake-link"
              aria-expanded={list}
              onClick={() => setList(!list)}
            >
              {list ? 'Hide' : 'Show'} requested {wanted.length === 1 ? 'movie' : 'movies'}
            </button>
          </Why>
          {list && (
            <ul className="intake-wanted">
              <Paged items={wanted}>
                {(movie) => (
                  <li key={movie.id}>
                    <a href={'#/movies/' + movie.id}>{label(movie)}</a>
                    {movie.downloading && <small> · downloading now</small>}
                  </li>
                )}
              </Paged>
            </ul>
          )}
        </>
      )}
    </section>
  )
}

/** Many of these are better settled by checking again, so a long list starts closed. */
function Maybe({
  items,
  open,
  toggle,
  children,
}: {
  items: Question[]
  open: boolean
  toggle: () => void
  children: (item: Question) => ReactNode
}) {
  const body = useId()
  return (
    <div className="intake-maybe">
      <button
        type="button"
        id="intake-maybe"
        aria-expanded={open}
        aria-controls={body}
        onClick={toggle}
      >
        <strong>Maybe already in your library</strong>
        <small>{count(items.length, 'movie')} · optional</small>
      </button>
      <div id={body} hidden={!open}>
        {open && <Paged items={items}>{children}</Paged>}
      </div>
    </div>
  )
}

function EpisodeSelect({
  writable,
  title,
  file,
  choose,
}: {
  writable: boolean
  title: CheckTitle
  file: CheckFile
  choose: Choose
}) {
  const [value, setValue] = useState('')
  const seasons = [...new Set(title.guide.map(([season]) => season))]
  return (
    <div className="intake-episode">
      <label>
        Episode of {title.choice?.title ?? title.name}
        <select disabled={!writable} value={value} onChange={(e) => setValue(e.target.value)}>
          <option value="" disabled>
            Choose an episode…
          </option>
          {seasons.map((season) => (
            <optgroup key={season} label={seasonName(season)}>
              {title.guide
                .filter(([s]) => s === season)
                .map(([s, n, name]) => (
                  <option key={n} value={s + '/' + n}>
                    {episodeCode({ season: s, episodes: [n] })} · {name || 'Episode ' + n}
                    {file.season === s && file.episodes.includes(n) ? ' (in the name)' : ''}
                  </option>
                ))}
            </optgroup>
          ))}
        </select>
      </label>
      <button
        type="button"
        disabled={!writable || !value}
        onClick={() => {
          const [season, episode] = value.split('/').map(Number)
          void choose.number(file, season, episode)
        }}
      >
        Use episode
      </button>
    </div>
  )
}

function ChangeMatch({
  open,
  toggle,
  title,
  writable,
}: {
  open: boolean
  toggle: () => void
  title: CheckTitle
  writable: boolean
}) {
  return (
    <button
      type="button"
      className="intake-link"
      aria-expanded={open}
      disabled={!writable}
      onClick={toggle}
    >
      Change
      <span className="sr"> the match of {matchName(title)}</span>
    </button>
  )
}

const renamed = (title: CheckTitle) =>
  !!title.libraryTitle && title.libraryTitle !== title.choice?.title

function MovieRow({
  movie: {
    title,
    files: [file],
  },
  choose,
  ...props
}: Props & { movie: Question; choose: Choose }) {
  const [change, setChange] = useState(false)
  const box = useId()
  return (
    <div className="intake-movie">
      <div className="intake-line">
        <input
          id={box}
          type="checkbox"
          disabled={!props.writable}
          checked={file.selected}
          onChange={(e) => void choose.files([file.id], e.target.checked)}
        />
        <label htmlFor={box}>
          <CatalogCover section="movies" src={title.choice?.image} />
          <span className="intake-name">
            <Name of={title.choice ?? { title: title.name, year: title.year }} />
            <code>{file.path}</code>
            <small>
              {fileSize(file.size)}
              {title.libraryId &&
                ` · in your library without a file${renamed(title) ? `, as ${title.libraryTitle}` : ''}`}
              {title.state === 'chosen' && ' · your match'}
            </small>
          </span>
        </label>
        <ChangeMatch
          open={change}
          toggle={() => setChange(!change)}
          title={title}
          writable={props.writable}
        />
      </div>
      {change && <Picker {...props} title={title} choose={choose} done={() => setChange(false)} />}
    </div>
  )
}

function ShowCard({
  show: { title, files },
  more,
  choose,
  ...props
}: Props & { show: Question; more: number; choose: Choose }) {
  const [change, setChange] = useState(false)
  const seasons = new Map<number, CheckFile[]>()
  for (const file of files) {
    const season = file.season ?? 0
    seasons.set(season, [...(seasons.get(season) ?? []), file])
  }
  const names = new Set(title.guide.map(([season]) => season))
  return (
    <article className="intake-show" aria-label={matchName(title)}>
      <div className="intake-line">
        <CatalogCover section="tvshows" src={title.choice?.image} />
        <span className="intake-name">
          <Name of={title.choice ?? { title: title.name, year: title.year }} />
          <small>
            {title.libraryId ? 'In your library' : 'New show'} ·{' '}
            {count(files.filter((file) => file.selected).length, 'episode')} selected
            {!!more && ` · ${count(more, 'question')} above`}
          </small>
        </span>
        <ChangeMatch
          open={change}
          toggle={() => setChange(!change)}
          title={title}
          writable={props.writable}
        />
      </div>
      {change && <Picker {...props} title={title} choose={choose} done={() => setChange(false)} />}
      {[...seasons]
        .sort(([a], [b]) => (a || 1e4) - (b || 1e4))
        .map(([season, list]) => (
          <SeasonFiles
            key={season}
            season={season}
            show={matchName(title)}
            total={title.guide.filter(([s]) => s === season).length}
            files={list}
            initial={files.length <= 24 || names.size === 1}
            writable={props.writable}
            choose={choose}
          />
        ))}
    </article>
  )
}

function SeasonFiles({
  season,
  show,
  total,
  files,
  initial,
  writable,
  choose,
}: {
  season: number
  show: string
  total: number
  files: CheckFile[]
  initial: boolean
  writable: boolean
  choose: Choose
}) {
  const [open, setOpen] = useState(initial)
  const body = useId()
  const selected = files.filter((file) => file.selected).length
  return (
    <div className="intake-season">
      <div className="intake-season-head">
        <input
          type="checkbox"
          aria-label={`${show}, ${seasonName(season)}: all files`}
          disabled={!writable}
          checked={selected === files.length}
          ref={(box) => {
            if (box) box.indeterminate = selected > 0 && selected < files.length
          }}
          onChange={(e) =>
            void choose.files(
              files.map((file) => file.id),
              e.target.checked
            )
          }
        />
        <button
          type="button"
          aria-expanded={open}
          aria-controls={body}
          onClick={() => setOpen(!open)}
        >
          <strong>{seasonName(season)}</strong>
          <small>
            {selected} of {count(total, 'episode')} selected
          </small>
        </button>
      </div>
      <div id={body} hidden={!open}>
        {open &&
          files.map((file) => (
            <label className="intake-line" key={file.id}>
              <input
                type="checkbox"
                disabled={!writable}
                checked={file.selected}
                onChange={(e) => void choose.files([file.id], e.target.checked)}
              />
              <b>{episodeCode(file)}</b>
              <span className="intake-name">
                <strong>{file.episodeTitle || 'Episode ' + file.episodes[0]}</strong>
                <code>{file.path}</code>
                <small>{fileSize(file.size)}</small>
              </span>
            </label>
          ))}
      </div>
    </div>
  )
}

function Dialog({
  title,
  busy,
  close,
  children,
}: {
  title: string
  busy: boolean
  close: () => void
  children: ReactNode
}) {
  const dialog = useRef<HTMLDialogElement>(null)
  const heading = useId()
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])
  return createPortal(
    <dialog
      className="intake-dialog"
      ref={dialog}
      aria-labelledby={heading}
      onCancel={(e) => {
        e.preventDefault()
        if (!busy) close()
      }}
    >
      <header>
        <h2 id={heading}>{title}</h2>
        <button type="button" className="icon" aria-label="Close" disabled={busy} onClick={close}>
          <X />
        </button>
      </header>
      {children}
    </dialog>,
    document.body
  )
}

function Sum({ rows }: { rows: [string, number][] }) {
  return (
    <dl className="intake-sum">
      {rows
        .filter(([, n]) => n)
        .map(([name, n]) => (
          <div key={name}>
            <dt>{name}</dt>
            <dd>{n.toLocaleString()}</dd>
          </div>
        ))}
    </dl>
  )
}

function Confirm({
  review,
  close,
  add,
}: {
  review: Review
  close: () => void
  add: (mounted: boolean) => Promise<void>
}) {
  const [busy, setBusy] = useState(false)
  const [mounted, setMounted] = useState(false)
  const { totals, root, path, unproven } = review
  const { near, named, wanted } = doubtful(review)
  return (
    <Dialog title={`Add ${count(totals.selected, 'file')} from ${root}?`} busy={busy} close={close}>
      <p className="intake-place">
        Library folder <strong>{root}</strong>
        <code>{path}</code>
      </p>
      <Sum
        rows={[
          ['Movies', totals.movies],
          ['Episodes', totals.episodes],
          ['New movies in your library', totals.newMovies],
          ['New shows in your library', totals.newShows],
          ['Already listed, now with a file', totals.filled],
          ['Requests fulfilled by these files', totals.requested],
          ['Open questions, left out', totals.open],
        ]}
      />
      <ul className="intake-facts">
        <li>Files stay where they are. Nothing is moved, renamed or copied.</li>
        <li>
          New titles are not requested or followed. Hamster does not download missing episodes or
          better releases for them.
        </li>
        <li>Follow settings and all other requests stay as they are.</li>
        <li>You can undo this later. Undo never deletes a file.</li>
      </ul>
      {!!wanted.length && (
        <Why>
          {count(near + named, 'movie')} left out may already be requested
          {!named && ' under another title'}. Hamster can still download the requested{' '}
          {wanted.length === 1 ? 'movie' : 'movies'}. Adding these files cancels no request.
        </Why>
      )}
      {!!totals.upgrades && (
        <Why>
          {count(totals.upgrades, 'file')} you selected belong to followed titles with automatic
          upgrades. Hamster may download better releases for them.
        </Why>
      )}
      {!!totals.downloading && (
        <Why>{count(totals.downloading, 'file')} you selected already have a download running.</Why>
      )}
      {unproven && (
        <label className="intake-mount">
          <input
            type="checkbox"
            checked={mounted}
            disabled={busy}
            onChange={(e) => setMounted(e.target.checked)}
          />
          <span>
            <span>
              The storage for <code>{path}</code> is connected
            </span>
            <small>
              Hamster has no files here yet, so it cannot tell a missing network share from a new
              folder. Check the mount on your server first.
            </small>
          </span>
        </label>
      )}
      <footer>
        <button type="button" disabled={busy} onClick={close}>
          Back
        </button>
        <button
          type="button"
          className="primary"
          disabled={busy || (unproven && !mounted)}
          onClick={() => {
            setBusy(true)
            void add(mounted)
          }}
        >
          {busy ? 'Adding…' : 'Add ' + count(totals.selected, 'file')}
        </button>
      </footer>
    </Dialog>
  )
}

function Result({
  request,
  writable,
  review,
  again,
  undo,
}: Props & { review: Review; again: () => Promise<void>; undo: () => void }) {
  const heading = useHeading()
  const [error, setError] = useState('')
  const titles = new Map(review.titles.map((title) => [title.id, title]))
  const of = (state: string) => review.files.filter((file) => file.state === state)
  const [added, failed, undone] = ['added', 'failed', 'undone'].map(of)
  const left = useUndoPreview(request, review.id, !!review.undoneAt && !!added.length)
  const parts = (files: CheckFile[]) => {
    const movies = files.filter((f) => titles.get(f.titleId ?? '')?.section === 'movies').length
    return [
      movies && count(movies, 'movie'),
      files.length - movies && count(files.length - movies, 'episode'),
    ]
      .filter(Boolean)
      .join(' and ')
  }
  return (
    <>
      <h2 ref={heading} tabIndex={-1}>
        {added.length ? `Added ${parts(added)}` : undone.length ? 'Undone' : 'Nothing was added'}
      </h2>
      <p role="status">
        {!!undone.length &&
          `${parts(undone)} taken out of your library again. The files are still in ${review.path}. `}
        {!!added.length && 'The files stayed where they were. Adding them started no download.'}
      </p>
      {!!failed.length && (
        <section className="intake-part">
          <h3>{count(failed.length, 'file')} not added</h3>
          <div className="intake-rows">
            <Paged items={failed}>
              {(file) => (
                <div className="intake-out" key={file.id}>
                  <strong>{file.detail}</strong>
                  <code>{file.path}</code>
                </div>
              )}
            </Paged>
          </div>
        </section>
      )}
      <div className="import-buttons intake-start">
        <button
          disabled={!writable}
          onClick={() => again().catch((e: unknown) => setError(message(e)))}
        >
          <RefreshCw />
          Check folder again
        </button>
        {!!added.length && (
          <button disabled={!writable} onClick={undo}>
            <Undo2 />
            Undo…
          </button>
        )}
      </div>
      {error && <p role="alert">{error}</p>}
      {!!review.undoneAt && !!added.length && !!left.data?.stays.length && (
        <section className="intake-part">
          <h3>Used or changed since, so undo left them alone</h3>
          <Stays titles={left.data.stays} />
        </section>
      )}
      {!!added.length && (
        <section className="intake-part">
          <h3>In your library now</h3>
          <div className="intake-rows">
            <Paged items={added}>
              {(file) => {
                const title = titles.get(file.titleId ?? '')
                return (
                  <div className="intake-out" key={file.id}>
                    <strong>
                      {title &&
                        (title.libraryId ? (
                          <a href={`#/${title.section}/${title.libraryId}`}>{matchName(title)}</a>
                        ) : (
                          matchName(title)
                        ))}{' '}
                      {episodeCode(file)}
                    </strong>
                    <code>{file.path}</code>
                  </div>
                )
              }}
            </Paged>
          </div>
        </section>
      )}
    </>
  )
}

/** Titles that undo leaves alone, each with the reason. */
function Stays({ titles }: { titles: UndoPreview['stays'] }) {
  return (
    <ul className="intake-rows intake-stays">
      {titles.map((title) => (
        <li key={title.id}>
          <strong>{label(title)}</strong>
          <small>
            {count(title.files, 'file')} ·{' '}
            {title.reasons.map((reason) => stayReasons[reason] ?? reason).join(', ')}
          </small>
        </li>
      ))}
    </ul>
  )
}

function useUndoPreview(request: Api, id: string, enabled = true) {
  return useQuery({
    queryKey: ['folder-check', id, 'undo'],
    queryFn: ({ signal }) =>
      request<UndoPreview>('imports/folders/' + id + '/undo', undefined, signal),
    staleTime: 0,
    gcTime: 0,
    // A summary must not change by itself while someone reads it.
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    // Someone continued the addition. The summary is ready when that is done.
    refetchInterval: ({ state }) => (state.data?.running ? 1000 : false),
    enabled,
  })
}

type UndoPreview = {
  remove: number
  restore: number
  files: number
  wanted: number
  /** Files that a paused addition has not reached. */
  waiting: number
  paused: boolean
  running: boolean
  /** Sent back with the confirmation, so that nothing else is undone. */
  revision: string
  stays: {
    section: string
    id: string
    title: string
    year: number | null
    files: number
    reasons: string[]
  }[]
}

function Undo({
  request,
  id,
  first,
  changed,
  close,
  done,
}: {
  request: Api
  id: string
  first: string
  /** The page behind the dialog may be out of date. */
  changed: () => void
  close: () => void
  done: () => Promise<void>
}) {
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState(first)
  const preview = useUndoPreview(request, id)
  const data = preview.data
  const paused = !!data?.paused
  const running = !!data?.running
  const wasRunning = useRef(false)
  useEffect(() => {
    if (wasRunning.current && !running) changed()
    wasRunning.current = running
  }, [running, changed])

  async function confirm(revision: string) {
    setBusy(true)
    setNotice('')
    try {
      await request('imports/folders/' + id + '/undo', { revision })
      return await done()
    } catch (e) {
      // Shows the new summary, which needs a confirmation of its own.
      if (e instanceof ApiError && e.status === 409) {
        await preview.refetch()
        changed()
      }
      setNotice(message(e))
    }
    setBusy(false)
  }

  return (
    <Dialog title="Undo this addition?" busy={busy} close={close}>
      {notice && <p role="alert">{notice}</p>}
      {preview.error && <p role="alert">{preview.error.message}</p>}
      {running && (
        <p role="status">
          Someone continued this addition. You can undo it when it has finished or paused.
        </p>
      )}
      {preview.isPending && <p role="status">Looking at what changed since…</p>}
      {data && !running && (
        <>
          <Sum
            rows={[
              ['Files unlinked', data.files],
              ['Titles removed from your library', data.remove],
              ['Titles that stay, without the file', data.restore],
              ['Titles left alone', data.stays.length],
            ]}
          />
          <ul className="intake-facts">
            <li>No file is deleted, moved or changed.</li>
            <li>Requests go back to what they were before.</li>
            {!!data.waiting && (
              <li>
                {count(data.waiting, 'file')} that {data.waiting === 1 ? 'is' : 'are'} not added yet{' '}
                {data.waiting === 1 ? 'is' : 'are'} left out.
              </li>
            )}
          </ul>
          {!!data.wanted && (
            <Why>
              {count(data.wanted, 'earlier request')} will be open again, so Hamster may download
              {data.wanted === 1 ? ' it' : ' them'} automatically.
            </Why>
          )}
          {!!data.stays.length && (
            <>
              <h3>Used or changed since, so left alone</h3>
              <Stays titles={data.stays} />
            </>
          )}
        </>
      )}
      <footer>
        <button type="button" disabled={busy} onClick={close}>
          Keep everything
        </button>
        <button
          type="button"
          className="primary"
          disabled={busy || !data || running || (!data.files && !paused)}
          onClick={(e) => {
            // The second half of a double click must not confirm a summary that just changed.
            if (data && e.detail < 2) void confirm(data.revision)
          }}
        >
          {busy
            ? 'Undoing…'
            : paused && data && !data.files
              ? 'Stop this addition'
              : 'Undo ' + count(data?.files ?? 0, 'file')}
        </button>
      </footer>
    </Dialog>
  )
}
