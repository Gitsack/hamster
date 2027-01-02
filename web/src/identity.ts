import { useEffect } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { Context } from './Tools'
import { timeLimit } from './timeLimit'

/** Where the keyboard goes on once everything is there again. */
let place: HTMLElement | null = null
export function keepPlace(element: HTMLElement | null) {
  place = element
}

/** Asks who is signed in. Without a connection it fails and says so, and goes on by itself later. */
function useQuestion(key: unknown[], ask?: Context['identify'], enabled = true) {
  return useQuery({
    queryKey: ['identity', ...key],
    enabled: !!ask && enabled,
    queryFn: ({ signal }) => timeLimit(ask!, signal, 10000),
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
    networkMode: 'always',
    refetchOnReconnect: true,
    refetchInterval: (query) => (query.state.data ? false : 60000),
  })
}

/** Asks again each time someone comes back to this tab, while the whole page is covered. */
export function useReturn(
  user: string | undefined,
  turn: number,
  ask: Context['identify'],
  open: boolean
) {
  const cache = useQueryClient()
  const { errorUpdateCount, isFetching, refetch } = useQuestion(
    ['return', user, turn],
    ask,
    !!user && open
  )
  return {
    /** Stays set while it is tried again, so that the message and its button do too. */
    failed: errorUpdateCount > 0,
    checking: isFetching,
    retry: async () => {
      if (!(await refetch()).data) return
      // Whatever else on the page failed along with it gets another try too.
      void cache.invalidateQueries({ predicate: (query) => !!query.state.error })
    },
  }
}

/**
 * Whether the server still knows this browser as this person since they came to this page. Tabs
 * share one cookie and may not hear about each other, so personal things that were saved earlier
 * stay hidden until then. Everything on one page shares one question, which is only asked when
 * there is something `personal` to show.
 */
export function useIdentity(context: Context | undefined, personal = true) {
  // The document asked who is signed in when it opened, with nothing saved from before.
  const first = !context || context.visit === 0
  const user = context?.user.id
  const cache = useQueryClient()
  const { data, errorUpdateCount, isFetching, refetch } = useQuestion(
    [user, context?.visit],
    context?.identify,
    !first && personal
  )
  const known = first || data === user
  const failed = !known && errorUpdateCount > 0
  useEffect(() => {
    if (!(known || failed) || !place?.isConnected || place.closest('[inert]')) return
    if (document.activeElement === document.body) place.focus({ preventScroll: true })
    place = null
  }, [known, failed])
  return {
    known,
    /** Keeps the space of what it is put on, but shows it to nobody until then. */
    veil: { 'data-unverified': !known, inert: !known },
    /** Stays set while it is tried again, so that the message and its button do too. */
    failed,
    checking: isFetching,
    check: async () => {
      if (known) return true
      if ((await refetch()).data !== user) return false
      // Whatever else on the page failed along with it gets another try too.
      for (const key of ['recommendations', 'resume'])
        void cache.invalidateQueries({ queryKey: [key, user] })
      return true
    },
  }
}
