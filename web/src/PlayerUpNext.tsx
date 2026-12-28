import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Play } from 'lucide-react'
import { preference } from './preferences'

const key = 'player.autoplay'
const path = '/api/v1/playback/episode/'
export const isEpisode = (src?: string) => !!src?.startsWith(path)

/** Whether the next episode starts by itself. Remembered in this browser. */
export function useAutoplay() {
  const [autoplay, setAutoplay] = useState(() => preference(key) !== 'off')
  function change(value: boolean) {
    preference(key, value ? 'on' : 'off')
    setAutoplay(value)
  }
  return [autoplay, change] as const
}

type Following = {
  id: string
  title: string
  show: string
  season: string
  art?: string | null
  duration?: number | null
}
/** An episode resumed from the dashboard is alone in the queue, so ask the server what follows. */
export function useFollowing(src: string, enabled: boolean) {
  const { data } = useQuery({
    queryKey: ['next-episode', src],
    enabled: enabled && isEpisode(src),
    queryFn: async ({ signal }) => {
      const response = await fetch(src + '/next', {
        signal,
        credentials: 'same-origin',
        redirect: 'error',
      })
      return response.ok ? ((await response.json()) as Following | null) : null
    },
    retry: false,
  })
  return (
    data && {
      src: path + data.id,
      kind: 'video' as const,
      title: data.title,
      subtitle: data.show + ' · ' + data.season,
      artist: data.show,
      album: data.season,
      art: data.art ?? undefined,
      duration: data.duration ?? undefined,
    }
  )
}

export function PlayerUpNext({
  title,
  subtitle,
  seconds,
  autoplay,
  setAutoplay,
  play,
  dismiss,
}: {
  title: string
  subtitle: string
  /** Time until it starts by itself, if it does. */
  seconds?: number
  autoplay: boolean
  setAutoplay: (value: boolean) => void
  play: () => void
  dismiss: () => void
}) {
  return (
    <section className="up-next" aria-label="Next episode">
      <p>
        Next episode
        {seconds !== undefined && <span>in {seconds} s</span>}
      </p>
      <strong role="status" title={title}>
        {title}
      </strong>
      <small>{subtitle}</small>
      <div>
        <button className="primary" onClick={play}>
          <Play />
          Play now
        </button>
        <button onClick={dismiss}>{seconds === undefined ? 'Hide' : 'Cancel'}</button>
        <label>
          <input
            type="checkbox"
            checked={autoplay}
            onChange={(event) => setAutoplay(event.target.checked)}
          />
          Autoplay
        </label>
      </div>
    </section>
  )
}
