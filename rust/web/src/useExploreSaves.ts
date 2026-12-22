import { useEffect, useState } from 'react'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import type { Api } from './api'
import type { Match } from './Discover'

export type ExploreSaves = ReturnType<typeof useExploreSaves>

type VideoMatch = Match & { providerId: string }

export function useExploreSaves(request: Api, userId: string, mediaType: 'movie' | 'tv') {
  const cache = useQueryClient()
  const [saved, setSaved] = useState<Set<string>>(new Set())
  const mutation = useMutation({
    mutationFn: async (item: VideoMatch) => {
      await request(
        'watchlist/' + mediaType + '/' + item.providerId,
        {
          title: Array.from(item.title).slice(0, 255).join(''),
          year: item.year,
          posterUrl: item.image && item.image.length <= 512 ? item.image : null,
          genres: item.genres?.slice(0, 20).map((g) => Array.from(g).slice(0, 64).join('')) ?? [],
        },
        undefined,
        'PUT'
      )
      return mediaType + '/' + item.providerId
    },
    onSuccess: (key) => {
      setSaved((current) => new Set(current).add(key))
      // Keep rows in place as the user browses. Refresh the feeds on their next visit.
      for (const queryKey of [['explore', userId], ['recommendations', userId], ['similar']])
        void cache.invalidateQueries({ queryKey, refetchType: 'none' })
    },
  })
  const { isSuccess, reset } = mutation
  useEffect(() => {
    if (!isSuccess) return
    const timeout = setTimeout(reset, 5000)
    return () => clearTimeout(timeout)
  }, [isSuccess, reset, mutation.variables])
  return { isSaved: (id: string) => saved.has(mediaType + '/' + id), mutation }
}
