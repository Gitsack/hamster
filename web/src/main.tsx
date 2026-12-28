import { applyDisplayMode, preference } from './preferences'
import { legacyRoute } from './routes'
import { Tools } from './Tools'
import { toolRoute } from './navigation'
import type { Api } from './api'
import { createRoot } from 'react-dom/client'
import { useCallback, useEffect, useState, useSyncExternalStore } from 'react'
import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query'
import App from './App'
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
  function clearSession() {
    cache.clear()
    setUser(null)
  }
  const request: Api = useCallback(
    async <T,>(path: string, body?: object, signal?: AbortSignal, method?: string): Promise<T> => {
      const response = await fetch('/api/v1/' + path, {
        method: method ?? (body === undefined ? 'GET' : 'POST'),
        headers: { 'X-Hamster': '1', ...(body && { 'Content-Type': 'application/json' }) },
        body: JSON.stringify(body),
        signal,
        redirect: 'error',
        credentials: 'same-origin',
      })
      if (!response.ok) {
        if (response.status === 401) {
          if (!signal?.aborted && path !== 'login') clearSession()
          throw new Error(
            path === 'login' ? 'Invalid email or password.' : 'Your session expired. Sign in again.'
          )
        }
        const problem = await response.json().catch(() => null)
        throw new Error(
          typeof problem?.error === 'string'
            ? problem.error
            : (problem?.error?.message ?? 'Request failed (' + response.status + ').')
        )
      }
      return response.status === 204 ? (undefined as T) : response.json()
    },
    []
  )
  useEffect(() => {
    const abort = new AbortController()
    request<User>('me', undefined, abort.signal)
      .then(setUser)
      .catch(() => {})
      .finally(() => setLoading(false))
    return () => abort.abort()
  }, [request])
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
        jobs: capabilities.data?.jobs ?? false,
        refresh: () => {
          void cache.invalidateQueries({ queryKey: ['library'] })
          void capabilities.refetch()
        },
      }
    : null
  const hash = useSyncExternalStore(subscribe, getRoute)
  const [, part, id] = hash.split('?')[0].split('/')
  const page = !part ? 'Overview' : toolRoute(part, id, !!user?.isAdmin)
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
  const selectedId = /^[a-f0-9-]{36}$/i.test(id ?? '') ? id : undefined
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
  return (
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
      selectedId={selectedId}
      navigate={navigate}
      key={user?.id ?? 'guest'}
      user={user}
      login={async (email, password) =>
        setUser((await request<{ user: User }>('login', { email, password })).user)
      }
      logout={async () => {
        if (user?.localAccess) {
          clearSession()
          return
        }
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
}

createRoot(document.getElementById('root')!).render(
  <QueryClientProvider client={cache}>
    <Library />
  </QueryClientProvider>
)
import './polish.css'
