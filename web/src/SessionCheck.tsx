import { useEffect, useLayoutEffect, useRef } from 'react'
import { Brand } from './App'
import { LoadFailure } from './LoadFailure'

/** Whether this browser is signed in is not known yet. `error` says why the last try failed. */
export type Check = { loading: boolean; error: Error | null }

/** Shown instead of the sign-in form until the server says who is, or that nobody is, signed in. */
export function SessionCheck({ check, retry }: { check: Check; retry: () => void }) {
  const { loading, error } = check
  const again = useRef(retry)
  useEffect(() => {
    again.current = retry
  })
  const failed = !!error && !loading
  useEffect(() => {
    if (!failed) return
    const resume = () => {
      if (!document.hidden) again.current()
    }
    window.addEventListener('online', resume)
    document.addEventListener('visibilitychange', resume)
    return () => {
      window.removeEventListener('online', resume)
      document.removeEventListener('visibilitychange', resume)
    }
  }, [failed])
  if (!error) return <p role="status">Opening library…</p>
  return (
    <main className="login">
      <div>
        <h1>
          <Brand />
        </h1>
        <LoadFailure
          title="Couldn’t open Hamster"
          error={error}
          loading={loading}
          retry={() => {
            if (!loading) retry()
          }}
        />
      </div>
    </main>
  )
}

/** The Retry button goes with the message. Leave the keyboard in the page that replaces it. */
export function useFocusAfterCheck(check: Check | null) {
  const focused = useRef(false)
  useLayoutEffect(() => {
    if (check) {
      focused.current = !!document.activeElement?.closest('.load-failure')
      return
    }
    if (!focused.current) return
    focused.current = false
    const main = document.querySelector('main')
    const target = main?.querySelector<HTMLElement>('[name=email]') ?? main
    if (target === main && main) main.tabIndex = -1
    target?.focus({ preventScroll: true })
  }, [check])
}
