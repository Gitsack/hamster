import { useQuery } from '@tanstack/react-query'
import { apiError } from './apiError'
import type { SubtitleOptions, SubtitleTrack } from './subtitleTracks'

/** The player has no API client of its own, so subtitles bring one for both places. */
export async function subtitleRequest<T>(
  path: string,
  { body, method, signal, keepalive }: Omit<RequestInit, 'body'> & { body?: object } = {}
): Promise<T> {
  const response = await fetch(path, {
    method: method ?? (body ? 'POST' : 'GET'),
    headers: { 'X-Hamster': '1', ...(body && { 'Content-Type': 'application/json' }) },
    body: body && JSON.stringify(body),
    signal,
    keepalive,
    credentials: 'same-origin',
    redirect: 'error',
  })
  if (!response.ok) throw apiError(response.status, await response.json().catch(() => null))
  return response.status === 204 ? (undefined as T) : response.json()
}

export const trackPath = (src: string, id: string) =>
  src + '/subtitles/' + encodeURIComponent(id)

/** Every subtitle track of one movie or episode file. */
export function useSubtitleTracks(src: string) {
  return useQuery({
    queryKey: ['subtitles', src],
    queryFn: ({ signal }) => subtitleRequest<SubtitleTrack[]>(src + '/subtitles', { signal }),
    retry: false,
  })
}

/** Preferred languages and whether this user can add subtitles. */
export function useSubtitleOptions() {
  return useQuery({
    queryKey: ['subtitle-options'],
    queryFn: ({ signal }) => subtitleRequest<SubtitleOptions>('/api/v1/subtitles/options', { signal }),
    retry: false,
  }).data
}

/** Languages of each episode file in a season, by playback path. */
export function useSeasonSubtitles(showId: string, season: number | undefined, wanted: boolean) {
  const preferred = useSubtitleOptions()?.preferred ?? []
  const { data } = useQuery({
    queryKey: ['subtitles', 'season', showId, season],
    enabled: wanted && season !== undefined && preferred.length > 0,
    queryFn: ({ signal }) =>
      subtitleRequest<Record<string, string[]>>(
        '/api/v1/playback/show/' + encodeURIComponent(showId) + '/subtitles?season=' + season,
        { signal }
      ),
    retry: false,
  })
  return { preferred, languages: data }
}
