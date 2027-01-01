import { applyDisplayMode, preference } from './preferences'
import { legacyRoute } from './routes'
import { Tools } from './Tools'
import { toolRoute } from './navigation'
import type { Api } from './api'
import { checkPush, dropOwner, holdOwner, keepOwner, turnOffPush } from './push'
import { apiError, ApiError, ConnectionError } from './apiError'
import { flushSync } from 'react-dom'
import { createRoot } from 'react-dom/client'
import { useReturn } from './identity'
import { useLook } from './look'
import { Withheld } from './Withheld'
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

/** What a session started cannot act, or be answered, as the next one. */
class SessionEnded extends DOMException {
  constructor() {
    super('Someone signed in or out in another tab. Try again.', 'AbortError')
  }
}

function Library() {
  const [user, setUser] = useState<User | null>(null)
  // Set until the server has answered. Only a 401 means that nobody is signed in.
  const [check, setCheck] = useState<Check | null>({ loading: true, error: null })
  useFocusAfterCheck(check)
  // Set while the server has refused this page's session and not yet said whose it is now.
  const [refused, setRefused] = useState(false)
  // One object per session of this tab, with the server's name for it. Tabs share one cookie, so
  // another tab can change the session behind this one at any time.
  const [bound, setBound] = useState<{ name?: string }>({})
  const session = useRef(bound)
  const shown = useRef<User>(null)
  const account = useRef<string>(undefined)
  const recheck = useRef((_refused: string) => {})
  // Settled once it is known whose session replaced the one that the server refused.
  const renewal = useRef<Promise<void>>(undefined)
  const renewed = useRef(false)
  const { look, asking, settle } = useLook()
  /** Continue as `next`. Everything another account, or other rights, could see is dropped. */
  const endSession = useCallback(
    (next: User | null = null, asked = asking()) => {
      session.current = { name: next?.session }
      setBound(session.current)
      if (next && next.id === shown.current?.id && next.isAdmin === shown.current.isAdmin)
        renewed.current = true
      else cache.clear()
      if (next) {
        // A title that the previous person left open is not something the next one opened.
        const [, part, id] = location.hash.split('?')[0].split('/')
        if (account.current && account.current !== next.id && id)
          if (sections.some((key) => key === part)) location.replace('#/' + part)
        account.current = next.id
      }
      shown.current = next
      setUser(next)
      setCheck(null)
      setRefused(false)
      settle(asked)
    },
    [asking, settle]
  )
  /** Requests of one session. What it started cannot act, or be answered, as the next one. */
  const requestFor = useCallback(
    (bound: { name?: string }): Api =>
      async <T,>(
        path: string,
        body?: object,
        signal?: AbortSignal,
        method?: string
      ): Promise<T> => {
        function current<R>(value: R): R {
          if (bound !== session.current) throw new SessionEnded()
          return value
        }
        current(null)
        const response = await fetch('/api/v1/' + path, {
          method: method ?? (body === undefined ? 'GET' : 'POST'),
          headers: {
            'X-Hamster': '1',
            ...(bound.name && { 'X-Hamster-Session': bound.name }),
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
        if (response.status === 412 && bound.name) {
          // The server refused, because the cookie is another session's. Hide this page before
          // anything else, then find out whose it is.
          session.current = {}
          recheck.current(bound.name)
          // The same for messages, which show titles outside the page.
          void holdOwner(account.current).catch(() => {})
          throw new SessionEnded()
        }
        if (!response.ok) {
          if (response.status === 401) {
            if (!signal?.aborted && path !== 'login') endSession()
            throw new Error(
              path === 'login'
                ? 'Invalid email or password.'
                : 'Your session expired. Sign in again.'
            )
          }
          throw current(apiError(response.status, await response.json().catch(() => null)))
        }
        return current(response.status === 204 ? (undefined as T) : await response.json())
      },
    [endSession]
  )
  /** For the pages. Questions go on once in a new session, but only when it is the same person's. */
  const request = useMemo((): Api => {
    const own = requestFor(bound)
    const owner = user?.id
    return async (path, body, signal, method = body ? 'POST' : 'GET') => {
      try {
        return await own(path, body, signal, method)
      } catch (error) {
        // Checking push is a question as well, only with an address in it.
        const read = method === 'GET' || path === 'me/push/check'
        if (!(error instanceof SessionEnded) || !read || !owner) throw error
        await renewal.current
        const next = session.current
        if (signal?.aborted || next === bound || shown.current?.id !== owner) throw error
        return await requestFor(next)(path, body, signal, method)
      }
    }
  }, [requestFor, bound, user?.id])
  const identify = useCallback(async () => {
    const abort = new AbortController()
    const timer = setTimeout(() => abort.abort(), checkTimeout)
    try {
      const me = await requestFor(session.current)<User>('me', undefined, abort.signal)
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
  }, [requestFor])
  /** Finds out who is signed in. A 401 ends the session in `requestFor`. */
  const verify = useCallback(
    async (keep = false, refused?: string) => {
      const started = session.current
      const asked = asking()
      // With `keep`, the page stays for the same person's new session, but hidden until then.
      if (!keep) setCheck((last) => ({ loading: true, error: last?.error ?? null }))
      try {
        const me = await identify()
        // Going on with the refused session would only be refused again, without end.
        if (refused && me.session === refused) throw new Error('The server refused this session.')
        endSession(me, asked)
      } catch (error) {
        if (started !== session.current) return
        if (keep) endSession()
        setCheck({ loading: false, error: error as Error })
      }
    },
    [identify, endSession, asking]
  )
  const { id: userId, isAdmin } = user ?? {}
  /** The same for the pages, and for everyone who comes back to this tab. */
  const confirm = useCallback(
    async (signal: AbortSignal) => {
      const asked = asking()
      const me = await request<User>('me', undefined, signal)
      // A server without session names cannot refuse this. Rights may have changed as well.
      if (me.id !== userId || me.isAdmin !== isAdmin) endSession(me, asked)
      // It answers the same question of the page as well.
      else if (settle(asked)) cache.setQueriesData({ queryKey: ['identity', me.id] }, me.id)
      return me.id
    },
    [request, endSession, userId, isAdmin, asking, settle]
  )
  const back = useReturn(userId, look.turn, confirm, look.open && !look.away)
  useEffect(() => {
    recheck.current = (refused) => {
      flushSync(() => setRefused(true))
      renewal.current = verify(true, refused)
    }
    void verify()
  }, [verify])
  useEffect(() => {
    // Another person may have turned notifications on in this browser. They end here.
    if (!user) return
    void checkPush(request).catch(() => {})
    if (!user.localAccess) return keepOwner(request, user.id)
    // Everyone on a trusted network shares that account, so it owns no private messages.
    void dropOwner().catch(() => {})
  }, [request, user])
  // Another tab shares the cookie, so its sign-in or sign-out changes this account as well.
  useEffect(() => {
    function changed(event: StorageEvent) {
      if (event.key !== sessionKey || event.newValue === (userId ?? '')) return
      // Also outdates a check that is still waiting, so the older answer cannot win.
      endSession()
      void verify()
    }
    window.addEventListener('storage', changed)
    return () => window.removeEventListener('storage', changed)
  }, [verify, endSession, userId])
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
  const hash = useSyncExternalStore(subscribe, getRoute)
  // Set while rendering, so that no page is ever drawn with the number of the one before.
  const [route, query] = hash.split('?')
  const [visit, setVisit] = useState({ route, count: 0 })
  if (visit.route !== route) setVisit({ route, count: visit.count + 1 })
  const context = user
    ? {
        user,
        visit: visit.count,
        identify: confirm,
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
  // A notification names its account. Someone else who clicks it does not get to the title.
  const addressee = new URLSearchParams(query).get('for')
  const allowed = !addressee || (addressee === user?.id && !user.localAccess)
  const [, part, id] = route.split('/', allowed ? undefined : 2)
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
  useEffect(() => {
    // Once every query uses the new session. Before that, its requests would only end at once.
    if (!renewed.current) return
    renewed.current = false
    void cache.invalidateQueries()
  }, [request])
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
        await dropOwner(user?.id).catch(() => {})
        await turnOffPush(request).catch(() => {})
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
      {user && (look.away || look.open || refused) && (
        <Withheld {...back} silent={refused || back.failed} failed={back.failed && !refused} />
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
