import { useEffect } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { Context } from './Tools'
import { timeLimit } from './timeLimit'

/** Where the keyboard was. What is hidden loses it, and should get it back. */
let place: Element | null = null
export function keepPlace(element = document.activeElement) {
  place = element
}

/**
 * Whether the server still knows this browser as this person since they came to this page, or back
 * to this tab. Tabs share one cookie and may not hear about each other, so personal things that
 * were saved earlier stay hidden until then. Everything on one page shares one question, which is
 * only asked when there is something `personal` to show.
 */
export function useIdentity(context: Context | undefined, personal = true) {
  // The document asked who is signed in when it opened, with nothing saved from before.
  const first = !context || context.visit === 0
  const user = context?.user.id
  const cache = useQueryClient()
  const { data, errorUpdateCount, isFetching, refetch } = useQuery({
    queryKey: ['identity', user, context?.visit],
    enabled: !first && !context.away && personal,
    queryFn: ({ signal }) => timeLimit(context!.identify, signal, 10000),
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
    // Without a connection it should fail and say so, and go on by itself later.
    networkMode: 'always',
    refetchOnReconnect: true,
    refetchInterval: (query) => (query.state.data ? false : 60000),
  })
  const known = first || data === user
  const failed = !known && errorUpdateCount > 0
  useEffect(() => {
    if (!(known || failed) || !place?.isConnected || place.closest('[inert]')) return
    if (document.activeElement === document.body)
      (place as HTMLElement).focus({ preventScroll: true })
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
