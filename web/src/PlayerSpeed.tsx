import { useEffect, useState, type RefObject } from 'react'
import { Gauge } from 'lucide-react'
import { preference } from './preferences'
import type { Media } from './types'

const speeds = [0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3]

/** Audiobooks and videos keep separate speeds. Music always plays at 1×. */
function speedKind(track: Media) {
  if (track.kind === 'video') return 'video'
  if (track.src.startsWith('/api/v1/playback/audiobook/')) return 'audiobook'
}

/** The remembered speed, applied to the element for as long as it is mounted. */
export function useSpeed(track: Media, media: RefObject<HTMLMediaElement | null>) {
  const kind = speedKind(track)
  const key = 'player.speed.' + kind
  const [speed, setSpeed] = useState(() => {
    const saved = kind ? Number(preference(key)) : 1
    return speeds.includes(saved) ? saved : 1
  })
  useEffect(() => {
    if (!media.current) return
    // Loading a new source resets the rate to the default one.
    media.current.defaultPlaybackRate = speed
    media.current.playbackRate = speed
  }, [speed, media])
  return {
    speed,
    setSpeed: kind
      ? (value: number) => {
          preference(key, String(value))
          setSpeed(value)
        }
      : undefined,
  }
}

export function PlayerSpeed({
  speed,
  change,
}: {
  speed: number
  change: (speed: number) => void
}) {
  return (
    <label className="player-select" title="Playback speed" data-active={speed !== 1}>
      <Gauge aria-hidden="true" />
      <span aria-hidden="true">{speed}×</span>
      <select
        aria-label="Playback speed"
        value={speed}
        onChange={(event) => change(Number(event.target.value))}
      >
        {speeds.map((value) => (
          <option key={value} value={value}>
            {value}×
          </option>
        ))}
      </select>
    </label>
  )
}
