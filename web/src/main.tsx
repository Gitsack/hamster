import { applyDisplayMode, preference } from './preferences'
import './menuTaps'
import { legacyRoute } from './routes'
import { Tools } from './Tools'
import { toolRoute } from './navigation'
import { apiError, ApiError, ConnectionError } from './apiError'
import { AccountChanged } from './AccountChanged'
import { ownChanges, type Send } from './ownChanges'
import { createRoot } from 'react-dom/client'
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { QueryCache, QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query'
import App from './App'
import { SkipLink } from './SkipLink'
import { SessionCheck, useFocusAfterCheck, type Check } from './SessionCheck'
import { sections, type Section, type User, type ScanPreview } from './types'
import { asItem, asDetail, type RecordData } from './catalog'

applyDisplayMode(preference('theme'))

const legacy = legacyRoute(location.pathname, location.search)
if (legacy) history.replaceState(null, '', '/#/' + legacy)

function subscribe(onChange: () => void) {
  window.addEventListener('hashchange', onChange)
  return () => window.removeEventListener('hashchange', onChange)
}
function navigate(section: Section, id?: string) {
  location.hash = '/' + section + (id ? '/' + encodeURIComponent(id) : '')
}
function getRoute() {
  return location.hash
}

const cache = new QueryClient({
  queryCache: new QueryCache({
    onError(error, query) {
      if (!(error instanceof ApiError && error.status === 403) || query.queryKey[0] !== 'library')
        return
      // A refusal takes the earlier titles away too, here and in every other library list.
      // After any other failure they stay, because the account may still see them.
      query.setState({ data: undefined, dataUpdatedAt: 0 })
      cache.removeQueries({ queryKey: ['library'], type: 'inactive' })
    },
  }),
  defaultOptions: { queries: { retry: false, staleTime: 30000 } },
})

/** Names the signed-in account, so other tabs notice when the shared cookie changes hands. */
const sessionKey = 'hamster.session'
/** How long to wait for the server to say who is signed in. */
const checkTimeout = 10000

function Library() {
  const [user, setUser] = useState<User | null>(null)
  // Set until the server has answered. Only a 401 means that nobody is signed in.
  const [check, setCheck] = useState<Check | null>({ loading: true, error: null })
  useFocusAfterCheck(check)
  // Who the server says is signed in, after it refused a change of the account `shown`.
  const [change, setChange] = useState<{ shown: User; current: User }>()
  // Counts accounts, not renders: an answer that belongs to an earlier one is dropped.
  const session = useRef(0)
  /** Drop everything the account could see, then continue as `next`. */
  const endSession = useCallback((next: User | null = null) => {
    session.current++
    cache.clear()
    setUser(next)
    setCheck(null)
    setChange(undefined)
  }, [])
  const send: Send = useCallback(
    async <T,>(
      path: string,
      body?: object,
      signal?: AbortSignal,
      method?: string,
      name?: string
    ): Promise<T> => {
      const started = session.current
      function current<R>(value: R): R {
        if (started !== session.current)
          throw new DOMException('The session this request belongs to has ended.', 'AbortError')
        return value
      }
      const response = await fetch('/api/v1/' + path, {
        method: method ?? (body === undefined ? 'GET' : 'POST'),
        headers: {
          'X-Hamster': '1',
          ...(name && { 'X-Hamster-Session': name }),
          ...(body && { 'Content-Type': 'application/json' }),
        },
        body: JSON.stringify(body),
        signal,
        redirect: 'error',
        credentials: 'same-origin',
      }).catch((error) => {
        throw current(error) instanceof TypeError ? new ConnectionError() : error
      })
      current(response)
      if (!response.ok) {
        if (response.status === 401) {
          if (!signal?.aborted && path !== 'login') endSession()
          throw new Error(
            path === 'login' ? 'Invalid email or password.' : 'Your session expired. Sign in again.'
          )
        }
        throw current(apiError(response.status, await response.json().catch(() => null)))
      }
      return current(response.status === 204 ? (undefined as T) : await response.json())
    },
    [endSession]
  )
  const request = useMemo(
    () => ownChanges(send, user, (current) => user && setChange({ shown: user, current })),
    // One per sign-in, so that a page that is gone cannot act for the next one.
    [send, user]
  )
  const identify = useCallback(async () => {
    const abort = new AbortController()
    const timer = setTimeout(() => abort.abort(), checkTimeout)
    try {
      const me = await send<User>('me', undefined, abort.signal)
      if (typeof me?.id !== 'string') throw new Error('The answer names no account.')
      return me
    } catch (error) {
      if (!abort.signal.aborted) throw error
      throw new ConnectionError(
        'Hamster is taking too long to answer. It may be busy or starting, so try again in a moment.'
      )
    } finally {
      clearTimeout(timer)
    }
  }, [send])
  /** Finds out who is signed in while nobody is shown. A 401 ends the session in `send`. */
  const verify = useCallback(async () => {
    const started = session.current
    setCheck((last) => ({ loading: true, error: last?.error ?? null }))
    try {
      endSession(await identify())
    } catch (error) {
      if (started === session.current) setCheck({ loading: false, error: error as Error })
    }
  }, [identify, endSession])
  useEffect(() => void verify(), [verify])
  // Another tab shares the cookie, so its sign-in or sign-out changes this account as well.
  const { id: userId, isAdmin } = user ?? {}
  useEffect(() => {
    function changed(event: StorageEvent) {
      if (event.key !== sessionKey || event.newValue === (userId ?? '')) return
      // Also outdates a check that is still waiting, so the older answer cannot win.
      endSession()
      void verify()
    }
    // Covers blocked storage and rights that changed meanwhile. Without an answer, keep going.
    function returned() {
      if (!userId || document.hidden) return
      identify().then(
        (me) => {
          if (me.id !== userId || me.isAdmin !== isAdmin) endSession(me)
        },
        () => {}
      )
    }
    window.addEventListener('storage', changed)
    document.addEventListener('visibilitychange', returned)
    return () => {
      window.removeEventListener('storage', changed)
      document.removeEventListener('visibilitychange', returned)
    }
  }, [identify, verify, endSession, userId, isAdmin])
  const capabilities = useQuery({
    queryKey: ['capabilities', user?.id],
    enabled: !!user,
    queryFn: ({ signal }) =>
      request<{ writable: boolean; jobs: boolean; media: string[] }>(
        'capabilities',
        undefined,
        signal
      ),
  })
  const tabs = {
    movies: 'movies',
    tvshows: 'tv',
    albums: 'music',
    books: 'books',
    artists: 'music',
    authors: 'books',
  }
  const enabled = sections.filter((key) => capabilities.data?.media?.includes(tabs[key]) ?? true)
  const context = user
    ? {
        user,
        enabled,
        request,
        writable: capabilities.data?.writable ?? false,
        ready: !capabilities.isPending,
        jobs: capabilities.data?.jobs ?? false,
        refresh: () => {
          void cache.invalidateQueries({ queryKey: ['library'] })
          void capabilities.refetch()
        },
      }
    : null
  const hash = useSyncExternalStore(subscribe, getRoute)
  const [, part, id] = hash.split('?')[0].split('/')
  const selectedId = /^[a-f0-9-]{36}$/i.test(id ?? '') ? id : undefined
  const inLibrary = sections.some((key) => key === part) && (!id || !!selectedId)
  const page = !part
    ? 'Overview'
    : (toolRoute(part, id, !!user?.isAdmin) ?? (inLibrary ? undefined : 'Not found'))
  const section =
    sections.find((key) => key === part && (id || enabled.includes(key))) ??
    enabled.find((key) => key !== 'artists' && key !== 'authors') ??
    'movies'
  useEffect(() => {
    if (!page) return
    return () => {
      void cache.invalidateQueries({ queryKey: ['library'] })
      void cache.invalidateQueries({ queryKey: ['capabilities'] })
      void cache.invalidateQueries({ queryKey: ['profile'] })
    }
  }, [page])
  const movies = useQuery({
    queryKey: ['library', user?.id, section],
    enabled: !!user && !page,
    // A lost connection should fail and say so, not wait on "Loading library…".
    networkMode: 'always',
    refetchOnReconnect: true,
    queryFn: async ({ signal }) => {
      const path = section === 'books' ? 'books?library=1' : section
      const result = await request<RecordData[]>(path, undefined, signal)
      return result.map((row) => asItem(section, row))
    },
  })
  if (check) return <SessionCheck check={check} retry={() => void verify()} />
  const app = (
    <App
      enabled={enabled}
      api={request}
      writable={context?.writable}
      checkSession={async () => {
        await request('me')
      }}
      context={context ?? undefined}
      page={page}
      actions={(item, section) =>
        context ? <Tools item={item} section={section} context={context} /> : null
      }
      section={section}
      selectedId={page ? undefined : selectedId}
      navigate={navigate}
      key={user ? user.id + user.isAdmin : 'guest'}
      user={user}
      login={async (email, password) => {
        const { user } = await request<{ user: User }>('login', { email, password })
        preference(sessionKey, user.id)
        // Also outdates an identity check that started before this sign-in.
        endSession(user)
      }}
      logout={async () => {
        if (user?.localAccess) {
          endSession()
          return
        }
        await request('logout', {})
        preference(sessionKey, '')
        endSession()
        // Re-evaluate the network policy and discard the previous account's cache.
        location.replace('/')
      }}
      movies={movies.data}
      error={page ? null : movies.error}
      loading={movies.isFetching}
      refresh={() => {
        void movies.refetch()
      }}
      detail={async (id) => {
        const row = movies.data?.find((movie) => movie.id === id)
        const result = await request<RecordData>(section + '/' + encodeURIComponent(id))
        return asDetail(section, result, row)
      }}
      roots={() => request<{ id: string; name: string }[]>('scan-roots')}
      scan={(rootFolderId, lookup) =>
        request<ScanPreview>('scan-preview', { rootFolderId, lookup })
      }
    />
  )
  return (
    <>
      {user && <SkipLink />}
      {app}
      {/* Not by id: a late answer to an earlier sign-in of the same person is obsolete too. */}
      {change && change.shown === user && (
        <AccountChanged {...change} close={() => setChange(undefined)} />
      )}
    </>
  )
}

createRoot(document.getElementById('root')!).render(
  <QueryClientProvider client={cache}>
    <Library />
  </QueryClientProvider>
)
import './polish.css'
