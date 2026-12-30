import { applyDisplayMode, preference } from './preferences'
import { legacyRoute } from './routes'
import { Tools } from './Tools'
import { toolRoute } from './navigation'
import type { Api } from './api'
import { checkPush, dropOwner, holdOwner, keepOwner, turnOffPush } from './push'
import { apiError } from './apiError'
import { createRoot } from 'react-dom/client'
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react'
import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query'
import App from './App'
import { SkipLink } from './SkipLink'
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

const cache = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 30000 } } })

function Library() {
  const [user, setUser] = useState<User | null>(null)
  const [loading, setLoading] = useState(true)
  // Tabs share one cookie, so another tab can change the session behind this one at any time.
  const session = useRef<string>(undefined)
  const account = useRef<string>(undefined)
  const become = useCallback((next: User | null) => {
    session.current = next?.session
    if (next && next.id === account.current) void cache.invalidateQueries()
    else cache.clear()
    if (next) {
      // A title that the previous person left open is not something the next one opened.
      const [, part, id] = location.hash.split('?')[0].split('/')
      if (account.current && account.current !== next.id && id)
        if (sections.some((key) => key === part)) location.replace('#/' + part)
      account.current = next.id
    }
    setUser(next)
  }, [])
  /** Requests of one session. What it started cannot act, or be answered, as the next one. */
  const requestFor = useCallback(
    (bound?: string): Api =>
      async <T,>(path: string, body?: object, signal?: AbortSignal, method?: string): Promise<T> => {
        const ended = () =>
          new DOMException('Someone signed in or out in another tab. Try again.', 'AbortError')
        function current<R>(value: R): R {
          if (bound !== session.current) throw ended()
          return value
        }
        current(null)
        const response = current(
          await fetch('/api/v1/' + path, {
            method: method ?? (body === undefined ? 'GET' : 'POST'),
            headers: {
              'X-Hamster': '1',
              ...(bound && { 'X-Hamster-Session': bound }),
              ...(body && { 'Content-Type': 'application/json' }),
            },
            body: JSON.stringify(body),
            signal,
            redirect: 'error',
            credentials: 'same-origin',
          })
        )
        if (response.status === 412 && bound) {
          // The server refused, because the cookie is another session's. Continue as that one.
          session.current = undefined
          void holdOwner(account.current).catch(() => {})
          void requestFor()<User>('me').then(become, () => become(null))
          throw ended()
        }
        if (!response.ok) {
          if (response.status === 401) {
            if (!signal?.aborted && path !== 'login') become(null)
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
    [become]
  )
  const request = useMemo(() => requestFor(user?.session), [requestFor, user?.session])
  useEffect(() => {
    const abort = new AbortController()
    requestFor()<User>('me', undefined, abort.signal)
      .then(become)
      .catch(() => {})
      .finally(() => setLoading(false))
    return () => abort.abort()
  }, [requestFor, become])
  useEffect(() => {
    // Another person may have turned notifications on in this browser. They end here.
    if (!user) return
    void checkPush(request).catch(() => {})
    if (!user.localAccess) return keepOwner(request, user.id)
    // Everyone on a trusted network shares that account, so it owns no private messages.
    void dropOwner().catch(() => {})
  }, [request, user])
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
  const [route, query] = hash.split('?')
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
    queryFn: async ({ signal }) => {
      const path = section === 'books' ? 'books?library=1' : section
      const result = await request<RecordData[]>(path, undefined, signal)
      return result.map((row) => asItem(section, row))
    },
  })
  if (loading) return <p role="status">Opening library…</p>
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
      key={user?.id ?? 'guest'}
      user={user}
      login={async (email, password) =>
        become((await request<{ user: User }>('login', { email, password })).user)
      }
      logout={async () => {
        if (user?.localAccess) {
          become(null)
          return
        }
        await dropOwner(user?.id).catch(() => {})
        await turnOffPush(request).catch(() => {})
        await request('logout', {})
        // Re-evaluate the network policy and discard the previous account's cache.
        location.replace('/')
      }}
      movies={movies.data}
      error={page ? undefined : movies.error?.message}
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
    </>
  )
}

createRoot(document.getElementById('root')!).render(
  <QueryClientProvider client={cache}>
    <Library />
  </QueryClientProvider>
)
import './polish.css'
