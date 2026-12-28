import { useCallback, useEffect, useRef, useState } from 'react'
import { Play, RotateCcw, X } from 'lucide-react'
import type { Card } from './Deck'
import { artworkBox, artworkUrl } from './artwork'

/** Reduced motion or a data-saver connection get a play button, not autoplay. */
function mayAutoplay(): boolean {
  if (typeof window === 'undefined') return false
  const saveData = (navigator as Navigator & { connection?: { saveData?: boolean } }).connection
    ?.saveData
  return !window.matchMedia('(prefers-reduced-motion: reduce)').matches && !saveData
}

/**
 * Set once the player reports that the browser blocked a trailer with sound
 * (iOS Safari always does, whatever the page gesture): later cards start
 * muted instead of being refused one by one.
 */
let soundRefusedThisVisit = false

export function Trailer({ card, videoKey }: { card: Card; videoKey?: string | null }) {
  const [broken, setBroken] = useState(false)
  const [hidden, setHidden] = useState(false)
  useEffect(() => {
    if (hidden) {
      setLoaded(false)
      setStarted(false)
      playerReady.current = false
      playerState.current = null
    }
  }, [hidden])
  const [playing, setPlaying] = useState(mayAutoplay)
  const [loaded, setLoaded] = useState(false)
  // Only once the player says it is actually playing does the backdrop give
  // way; an embed-disabled or region-blocked video never gets that far.
  const [started, setStarted] = useState(false)
  const [failed, setFailed] = useState(false)
  // Autoplay can be refused without a word (iOS Low Power Mode, some
  // blockers). After a few seconds without playback the player is shown as it
  // is, with YouTube's own play button.
  const [stalled, setStalled] = useState(false)
  // Autoplay with sound is attempted only after the start stage's click, and
  // only until a browser has said no. Fixed for the card's life: a refusal is
  // answered by muting the running player, not by reloading it.
  const [withSound] = useState(() => !soundRefusedThisVisit)
  const stripRef = useRef<HTMLDivElement>(null)
  const frameRef = useRef<HTMLIFrameElement>(null)

  const command = useCallback(
    (
      func: 'playVideo' | 'pauseVideo' | 'mute' | 'unloadModule' | 'addEventListener',
      args: unknown[] = []
    ) => {
      frameRef.current?.contentWindow?.postMessage(
        JSON.stringify({ event: 'command', func, args }),
        'https://www.youtube-nocookie.com'
      )
    },
    []
  )

  // The player's last reported state, so scrolling back resumes a trailer
  // only if it was playing when it scrolled away — never one the user paused.
  const playerState = useRef<number | null>(null)
  // The player has answered at all; until then its silence says nothing.
  const playerReady = useRef(false)
  const resumeOnReturn = useRef(false)
  const captionsCleared = useRef(false)

  // Scrolled away or tab hidden: pause, rather than play on to nobody.
  useEffect(() => {
    const el = stripRef.current
    if (!el || hidden || !loaded || typeof IntersectionObserver === 'undefined') return
    let visible = true
    const sync = () => {
      if (visible && !document.hidden) {
        if (resumeOnReturn.current) command('playVideo')
        resumeOnReturn.current = false
      } else if (playerState.current === 1) {
        resumeOnReturn.current = true
        command('pauseVideo')
      }
    }
    const observer = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting
      sync()
    })
    observer.observe(el)
    document.addEventListener('visibilitychange', sync)
    return () => {
      observer.disconnect()
      document.removeEventListener('visibilitychange', sync)
    }
  }, [loaded, command, hidden])

  useEffect(() => {
    if (!loaded || hidden) return
    const onMessage = (e: MessageEvent) => {
      if (
        e.origin !== 'https://www.youtube-nocookie.com' ||
        e.source !== frameRef.current?.contentWindow ||
        typeof e.data !== 'string'
      )
        return
      let msg: { event?: string; info?: unknown }
      try {
        msg = JSON.parse(e.data)
      } catch {
        return
      }
      const state =
        msg.event === 'onStateChange'
          ? msg.info
          : msg.event === 'infoDelivery'
            ? (msg.info as { playerState?: number } | null)?.playerState
            : undefined
      if (typeof state === 'number') playerState.current = state
      if (state === 1) {
        setStarted(true)
        // Captions follow the viewer's YouTube settings or a language
        // mismatch; start without them. The CC button still turns them on.
        if (!captionsCleared.current) {
          captionsCleared.current = true
          command('unloadModule', ['captions'])
          command('unloadModule', ['cc'])
        }
      }
      if (msg.event === 'onReady' || msg.event === 'initialDelivery') {
        if (!playerReady.current) {
          command('addEventListener', ['onAutoplayBlocked'])
          command('addEventListener', ['onError'])
          command('addEventListener', ['onStateChange'])
        }
        playerReady.current = true
        tries = 31
      }
      // The browser won't play it with sound: play it muted, and start the
      // rest of the visit's trailers that way. YouTube's volume control is
      // still there to turn it up.
      if (msg.event === 'onAutoplayBlocked') {
        soundRefusedThisVisit = true
        playMuted()
      }
      if (msg.event === 'onError') setFailed(true)
    }
    const playMuted = () => {
      command('mute')
      command('playVideo')
    }
    window.addEventListener('message', onMessage)
    // Ask the player to report its state back. It ignores the request until it
    // has booted, so keep asking until it answers or plainly never will.
    let tries = 0
    const listen = window.setInterval(() => {
      if (++tries > 30) return window.clearInterval(listen)
      frameRef.current?.contentWindow?.postMessage(
        JSON.stringify({ event: 'listening', id: 1, channel: 'widget' }),
        'https://www.youtube-nocookie.com'
      )
    }, 250)
    return () => {
      window.clearInterval(listen)
      window.removeEventListener('message', onMessage)
    }
  }, [loaded, command, hidden])

  useEffect(() => {
    if (hidden || failed || !videoKey || !playing || started) return
    const t = window.setTimeout(() => {
      if (playerReady.current) setStalled(true)
      else setFailed(true)
    }, 8000)
    return () => window.clearTimeout(t)
  }, [videoKey, playing, started, withSound, hidden, failed])

  // The block can be reported before the player has taken our subscription.
  // As a fallback, a player that has answered but sits unstarted for four
  // visible seconds is taken as blocked too — this trailer only. Buffering is
  // the player trying, and a trailer that won't embed or was paused out of
  // sight isn't the browser's doing.
  useEffect(() => {
    if (!loaded || started || failed || !withSound) return
    let unstarted = 0
    const t = window.setInterval(() => {
      const state = playerState.current
      const idle = state === null || state === -1 || state === 5
      if (!playerReady.current || !idle || document.hidden) return
      if (++unstarted < 4) return
      window.clearInterval(t)
      command('mute')
      command('playVideo')
    }, 1000)
    return () => window.clearInterval(t)
  }, [loaded, started, failed, withSound, command])

  const backdrop = artworkUrl(card.backdropUrl, 'backdrop')
  const src =
    videoKey && /^[a-zA-Z0-9_-]{6,32}$/.test(videoKey)
      ? 'https://www.youtube-nocookie.com/embed/' +
        videoKey +
        '?autoplay=1&mute=' +
        (withSound ? 0 : 1) +
        '&controls=1&playsinline=1&loop=1&playlist=' +
        videoKey +
        '&rel=0&enablejsapi=1&disablekb=1&origin=' +
        encodeURIComponent(location.origin)
      : null
  if (!src && (!backdrop || broken)) return null
  if (hidden)
    return (
      <button className="match-resume" onClick={() => setHidden(false)}>
        <Play />
        Show trailer
      </button>
    )
  return (
    <div ref={stripRef} className="match-trailer">
      {backdrop && !broken && (
        <img
          src={backdrop}
          alt=""
          width={artworkBox.backdrop.width}
          height={artworkBox.backdrop.height}
          decoding="async"
          referrerPolicy="no-referrer"
          draggable={false}
          onError={() => setBroken(true)}
        />
      )}
      {src && playing && !failed && (
        <iframe
          ref={frameRef}
          title={card.title + ' trailer'}
          src={src}
          style={{ opacity: started || stalled || !backdrop || broken ? 1 : 0 }}
          onLoad={() => setLoaded(true)}
          allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
          allowFullScreen
          referrerPolicy="strict-origin-when-cross-origin"
        />
      )}
      {src && !playing && (
        <button className="match-play" onClick={() => setPlaying(true)}>
          <Play />
          Trailer
        </button>
      )}
      {src && failed && (
        <button
          className="match-play"
          onClick={() => {
            setLoaded(false)
            setStarted(false)
            playerReady.current = false
            playerState.current = null
            setFailed(false)
          }}
        >
          <RotateCcw />
          Retry trailer
        </button>
      )}
      {src && (
        <button aria-label="Hide trailer" onClick={() => setHidden(true)}>
          <X />
        </button>
      )}
    </div>
  )
}
