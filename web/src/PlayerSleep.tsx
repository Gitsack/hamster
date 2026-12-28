import { useEffect, useRef, useState } from 'react'
import { Moon } from 'lucide-react'

/** Pause at a point in time, or when the current track ends. */
export type Sleep = { minutes: number; at: number } | 'end'
const lengths = [15, 30, 45, 60]

export function PlayerSleep({
  sleep,
  change,
  pause,
}: {
  sleep?: Sleep
  change: (sleep?: Sleep) => void
  pause: () => void
}) {
  const [now, setNow] = useState(Date.now)
  const expire = useRef(() => {})
  expire.current = () => {
    pause()
    change(undefined)
  }
  useEffect(() => {
    if (typeof sleep !== 'object') return
    const { at } = sleep
    // Compare with the clock on every tick. Browsers slow timers in background tabs.
    function tick() {
      if (Date.now() >= at) expire.current()
      else setNow(Date.now())
    }
    tick()
    const timer = setInterval(tick, 1000)
    return () => clearInterval(timer)
  }, [sleep])
  const left = typeof sleep === 'object' && Math.max(1, Math.ceil((sleep.at - now) / 60000))
  const status = left ? left + ' min' : sleep === 'end' ? 'End' : ''
  return (
    <label
      className="player-select"
      title={
        left
          ? 'Pauses in ' + status
          : sleep === 'end'
            ? 'Pauses at the end of this track'
            : 'Sleep timer'
      }
      data-active={!!sleep}
    >
      <Moon aria-hidden="true" />
      {status && <span aria-hidden="true">{status}</span>}
      <select
        aria-label="Sleep timer"
        value={typeof sleep === 'object' ? sleep.minutes : (sleep ?? '')}
        onChange={(event) => {
          const { value } = event.target
          const minutes = Number(value)
          change(
            value === 'end'
              ? 'end'
              : minutes
                ? { minutes, at: Date.now() + minutes * 60000 }
                : undefined
          )
        }}
      >
        <option value="">Sleep timer off</option>
        {lengths.map((minutes) => (
          <option key={minutes} value={minutes}>
            {minutes} minutes
          </option>
        ))}
        <option value="end">End of track</option>
      </select>
    </label>
  )
}
