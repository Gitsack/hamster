import { Sheet } from './Sheet'
import type { User } from './types'

const label = (user: User) => user.fullName || user.email

/** Shown when the server refused a change, because the browser is someone else's by now. */
export function AccountChanged({
  shown,
  current,
  close,
}: {
  /** Whose page this is. */
  shown: User
  /** Who is signed in now. */
  current: User
  close: () => void
}) {
  return (
    <Sheet title="Change not saved" close={close}>
      <p role="alert">
        This browser is now signed in as <strong>{label(current)}</strong>, but this page belongs to{' '}
        <strong>{label(shown)}</strong>. Your change was not saved to either account.
      </p>
      <p>
        To save it as {label(shown)}, sign in as {label(shown)} in another tab, then come back and
        try again. Continuing as {label(current)} opens the start page and discards anything you
        typed here.
      </p>
      <div className="actions">
        <button className="primary" onClick={() => location.replace('/')}>
          Continue as {label(current)}
        </button>
        <button onClick={close}>Stay on this page</button>
      </div>
    </Sheet>
  )
}
