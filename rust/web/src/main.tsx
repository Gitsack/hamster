import { createRoot } from 'react-dom/client'
import { useState, useSyncExternalStore } from 'react'
import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query'
import App from './App'
import { sections, type Section, type User, type ScanPreview } from './types'
import { asItem, asDetail, type RecordData } from './catalog'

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
  // Closing or reloading this tab discards its bearer token.
  const [session, setSession] = useState<{ user: User; token: string } | null>(null)
  function clearSession() {
    cache.clear()
    setSession((current) => (current === session ? null : current))
  }

  async function request<T>(path: string, body?: object, signal?: AbortSignal): Promise<T> {
    const response = await fetch('/api/v1/' + path, {
      method: body === undefined ? 'GET' : 'POST',
      headers: {
        ...(session && { Authorization: 'Bearer ' + session.token }),
        ...(body && { 'Content-Type': 'application/json' }),
      },
      body: JSON.stringify(body),
      signal,
      redirect: 'error',
    })
    if (!response.ok) {
      if (response.status === 401) {
        if (session) clearSession()
        throw new Error(
          session ? 'Your session expired. Sign in again.' : 'Invalid email or password.'
        )
      }
      const problem = await response.json().catch(() => null)
      throw new Error(
        typeof problem?.error === 'string'
          ? problem.error
          : 'Request failed (' + response.status + ').'
      )
    }
    return response.status === 204 ? (undefined as T) : response.json()
  }
  const hash = useSyncExternalStore(subscribe, getRoute)
  const [, part, id] = hash.split('/')
  const section = sections.find((key) => key === part) ?? 'movies'
  const selectedId = /^[a-f0-9-]{36}$/i.test(id ?? '') ? id : undefined
  const movies = useQuery({
    queryKey: ['library', session?.user.id, section],
    enabled: !!session,
    queryFn: async ({ signal }) => {
      const path = section === 'books' ? 'books?library=1' : section
      const result = await request<RecordData[]>(path, undefined, signal)
      return result.map((row) => asItem(section, row))
    },
  })
  return (
    <App
      section={section}
      selectedId={selectedId}
      navigate={navigate}
      key={session?.user.id ?? 'guest'}
      user={session?.user ?? null}
      login={async (email, password) =>
        setSession(await request<{ user: User; token: string }>('login', { email, password }))
      }
      logout={async () => {
        try {
          await request('logout', {})
        } catch {
          /* Always end the local session. */
        } finally {
          history.replaceState(null, '', location.pathname)
          clearSession()
        }
      }}
      movies={movies.data}
      error={movies.error?.message}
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
