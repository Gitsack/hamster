import { Check, FolderSearch } from 'lucide-react'
import { ApiError } from './apiError'
import { Sheet } from './Sheet'
import './leftover.css'

/** Files that an undone folder addition left behind, as the server sees them right now. */
export type Leftover = {
  state: 'present' | 'changed' | 'unknown'
  count: number
  paths: string[]
  folders: { id: string; name: string }[]
  /** Only title and year agree. It may be another film. */
  unsure?: boolean
}

export function leftoverOf(error: unknown) {
  if (!(error instanceof ApiError) || error.status !== 409) return
  return (error.body as { leftover?: Leftover } | null)?.leftover
}

const steps = {
  approve: {
    does: 'Approving adds the title as wanted',
    rest: 'approve this request to get only those',
    anyway: 'Approve anyway',
  },
  add: {
    does: 'Adding it here marks the title as wanted',
    rest: 'request those on the page of the show',
    anyway: 'Add anyway',
  },
  request: {
    does: 'Requesting marks this as wanted',
    rest: 'request only those afterwards',
    anyway: 'Request anyway',
  },
}

/** Before a step that could download what is already on disk. It never links anything. */
export function LeftoverSheet({
  action,
  title,
  show,
  found,
  busy,
  notice,
  close,
  accept,
}: {
  action: keyof typeof steps
  title: string
  show: boolean
  found: Leftover
  busy: boolean
  notice: string
  close: () => void
  accept: () => void
}) {
  const step = steps[action]
  const { state, count, paths, folders, unsure } = found
  const one = count === 1
  const files = one ? 'a file' : count.toLocaleString() + ' files'
  const heading = {
    present: 'Already in your folder',
    changed: 'Maybe still in your folder',
    unknown: 'Folder could not be checked',
  }[state]
  return (
    <Sheet
      title={heading}
      close={() => {
        if (!busy) close()
      }}
    >
      <div className="leftover">
        <p>
          {state === 'present' ? (
            <>
              Hamster just found {files} of <strong>{title}</strong>. {one ? 'It is' : 'They are'}{' '}
              not linked, because the addition was undone.
            </>
          ) : state === 'changed' ? (
            <>
              <strong>{title}</strong> was linked from here before the addition was undone.{' '}
              {one ? 'The file has' : 'The files have'} changed since, so Hamster cannot tell
              whether {one ? 'it is' : 'they are'} still this title.
            </>
          ) : (
            <>
              <strong>{title}</strong> was linked from here before the addition was undone. Hamster
              cannot find {one ? 'the file' : 'the files'} now. The storage may be disconnected, or
              everything was removed.
            </>
          )}
        </p>
        {unsure && (
          <p>
            Only title and year match, so it could also be another film of that name. Compare the
            file before you decide.
          </p>
        )}
        <ul>
          {paths.map((path) => (
            <li key={path}>
              <code>{path}</code>
            </li>
          ))}
          {count > paths.length && <li>and {(count - paths.length).toLocaleString()} more</li>}
        </ul>
        <p>
          {step.does}, so Hamster may download it again. To use what you have, check the folder and
          confirm the match there. Nothing is linked before that.
          {show && ` If episodes are still missing then, ${step.rest}.`}
        </p>
        {notice && <p role="alert">{notice}</p>}
        <div className="leftover-actions">
          {folders.map((folder) => (
            <button
              key={folder.id}
              className="primary"
              disabled={busy}
              onClick={() => {
                location.hash = '#/tools/imports/library?folder=' + folder.id
              }}
            >
              <FolderSearch />
              Check {folder.name}
            </button>
          ))}
          <button disabled={busy} onClick={accept}>
            <Check />
            {step.anyway}
          </button>
        </div>
      </div>
    </Sheet>
  )
}
