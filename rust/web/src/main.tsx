import { createRoot } from 'react-dom/client'
import { useState } from 'react'
import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query'
import App from './App'
import type { Movie, MovieDetail, User, ScanPreview } from './types'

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
  const movies = useQuery({
    queryKey: ['movies', session?.user.id],
    enabled: !!session,
    queryFn: ({ signal }) => request<Movie[]>('movies', undefined, signal),
  })
  return (
    <App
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
        if (!row) throw new Error('Refresh your library to open this movie.')
        return { ...row, ...(await request<MovieDetail>('movies/' + encodeURIComponent(id))) }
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
