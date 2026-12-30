import { useQuery, useQueryClient } from '@tanstack/react-query'
import type { Context } from './Tools'
import { timeLimit } from './timeLimit'

/**
 * Whether the server still knows this browser as this person since they came to this page. Tabs
 * share one cookie and may not hear about each other, so an answer that was saved earlier stays
 * hidden until then. Everything on one page shares one question.
 */
export function useIdentity({ user, visit, identify }: Context) {
  // The document asked who is signed in when it opened, with nothing saved from before.
  const first = visit === 0
  const cache = useQueryClient()
  const { data, errorUpdateCount, isFetching, refetch } = useQuery({
    queryKey: ['identity', user.id, visit],
    enabled: !first,
    queryFn: ({ signal }) => timeLimit(identify, signal, 10000),
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
    // Without a connection it should fail and say so, and go on by itself later.
    networkMode: 'always',
    refetchOnReconnect: true,
    refetchInterval: (query) => (query.state.data ? false : 60000),
  })
  const known = first || data === user.id
  return {
    known,
    /** Stays set while it is tried again, so that the message and its button do too. */
    failed: !known && errorUpdateCount > 0,
    checking: isFetching,
    check: async () => {
      if (known) return true
      if ((await refetch()).data !== user.id) return false
      // Whatever else on the page failed along with it gets another try too.
      void cache.invalidateQueries({ queryKey: ['recommendations', user.id] })
      return true
    },
  }
}
