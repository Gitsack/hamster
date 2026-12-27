import { useQuery } from '@tanstack/react-query'
import type { Api } from './api'

type Extra = {
  genres?: string[]
  backdropUrl?: string
  overview?: string
  rating?: number
  runtime?: number
  seasons?: number
  episodes?: number
  key: string | null
  directors?: { id: number; name: string }[]
  collection?: { id: number; name: string }
  cast: { id?: number; name: string; character?: string; photo?: string }[]
}

export function useExtras(request: Api | undefined, kind: string, id: string, enabled = true) {
  return useQuery({
    enabled: enabled && !!request && !!id,
    queryKey: ['video-extras', kind, id],
    queryFn: ({ signal }) =>
      request!<Extra>('for-you/extras/' + kind + '/' + id, undefined, signal),
    staleTime: 3600000,
  })
}
