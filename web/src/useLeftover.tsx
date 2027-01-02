import { useEffect, useRef, useState } from 'react'
import type { Api } from './api'
import { LeftoverSheet, type Leftover } from './LeftoverSheet'

/** What is about to be marked as wanted, which is what lets Hamster download it. */
export type Wanted = {
  kind: 'movie' | 'tv'
  title: string
  /** TMDB or library ID. A movie that is typed in has a year instead. */
  id?: string | null
  year?: number
  /** All regular seasons if left out. */
  seasons?: number[]
  episode?: number
}

const certainty = ['unknown', 'changed', 'present']

/**
 * Administrators only. Asks before a title is wanted whose files an undo left in a folder.
 * `confirm` answers at once if there is nothing to ask, and false if the sheet was closed.
 */
export function useLeftover(request: Api | undefined, action: 'add' | 'request') {
  const [asked, setAsked] = useState<{ wanted: Wanted; found: Leftover }>()
  const [busy, setBusy] = useState(false)
  const [notice, setNotice] = useState('')
  const answer = useRef<((go: boolean) => void) | undefined>(undefined)
  useEffect(() => () => answer.current?.(false), [])

  async function look({ kind, title, id, year, seasons, episode }: Wanted) {
    const query = new URLSearchParams({ kind })
    if (id) query.set('id', id)
    else if (year) {
      query.set('title', title)
      query.set('year', String(year))
    }
    if (seasons) query.set('seasons', seasons.join(','))
    if (episode) query.set('episode', String(episode))
    return (await request!<{ leftover: Leftover | null }>('imports/leftover?' + query)).leftover
  }
  function settle(go: boolean) {
    setAsked(undefined)
    setNotice('')
    answer.current?.(go)
    answer.current = undefined
  }
  async function confirm(wanted: Wanted) {
    const found = await look(wanted)
    if (!found) return true
    answer.current?.(false)
    setAsked({ wanted, found })
    return new Promise<boolean>((resolve) => (answer.current = resolve))
  }
  /** Something more certain than what was shown asks again, as an approval does. */
  async function anyway() {
    if (!asked || busy) return
    setBusy(true)
    setNotice('')
    try {
      const found = await look(asked.wanted)
      if (found && certainty.indexOf(found.state) > certainty.indexOf(asked.found.state))
        setAsked({ ...asked, found })
      else settle(true)
    } catch (e) {
      setNotice((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  const sheet = asked && (
    <LeftoverSheet
      action={action}
      title={asked.wanted.title}
      show={asked.wanted.kind === 'tv'}
      found={asked.found}
      busy={busy}
      notice={notice}
      close={() => settle(false)}
      accept={() => void anyway()}
    />
  )
  return { confirm, sheet }
}
