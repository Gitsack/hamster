import { useEffect, useRef } from 'react'
import { artworkUrl } from './artwork'

type Session = {
  title: string
  artist: string
  album?: string
  art?: string
  playing: boolean
  position: number
  duration: number
  speed: number
  play: () => void
  pause: () => void
  seek: (position: number) => void
  skip: (seconds: number) => void
  previous?: () => void
  next?: () => void
}

/** Lock screen, headset and media key controls. */
export function useMediaSession(session: Session) {
  const { title, artist, album, art, playing, position, duration, speed } = session
  const latest = useRef(session)
  latest.current = session
  const supported = 'mediaSession' in navigator
  const previous = !!session.previous
  const next = !!session.next

  useEffect(() => {
    if (!supported) return
    const src = artworkUrl(art, 'poster')
    navigator.mediaSession.metadata = new MediaMetadata({
      title,
      artist,
      album: album ?? '',
      artwork: src ? [{ src }] : [],
    })
    return () => {
      navigator.mediaSession.metadata = null
    }
  }, [supported, title, artist, album, art])

  useEffect(() => {
    if (!supported) return
    const handlers: [MediaSessionAction, MediaSessionActionHandler | null][] = [
      ['play', () => latest.current.play()],
      ['pause', () => latest.current.pause()],
      ['seekbackward', (details) => latest.current.skip(-(details.seekOffset || 10))],
      ['seekforward', (details) => latest.current.skip(details.seekOffset || 10)],
      [
        'seekto',
        (details) => {
          // Wait for the end of a drag. Each seek may restart a conversion.
          if (!details.fastSeek && details.seekTime != null) latest.current.seek(details.seekTime)
        },
      ],
      ['previoustrack', previous ? () => latest.current.previous?.() : null],
      ['nexttrack', next ? () => latest.current.next?.() : null],
    ]
    function register(action: MediaSessionAction, handler: MediaSessionActionHandler | null) {
      try {
        navigator.mediaSession.setActionHandler(action, handler)
      } catch {
        /* This browser does not know the action. */
      }
    }
    for (const [action, handler] of handlers) register(action, handler)
    return () => {
      for (const [action] of handlers) register(action, null)
    }
  }, [supported, previous, next])

  useEffect(() => {
    if (!supported) return
    navigator.mediaSession.playbackState = playing ? 'playing' : 'paused'
    return () => {
      navigator.mediaSession.playbackState = 'none'
    }
  }, [supported, playing])

  useEffect(() => {
    if (!supported || !navigator.mediaSession.setPositionState) return
    if (duration > 0 && Number.isFinite(duration))
      navigator.mediaSession.setPositionState({
        duration,
        playbackRate: speed,
        position: Math.max(0, Math.min(position, duration)),
      })
    else navigator.mediaSession.setPositionState()
  }, [supported, position, duration, speed])
}
