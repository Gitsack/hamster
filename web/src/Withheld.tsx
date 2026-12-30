import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { Brand } from './App'
import './withheld.css'

/**
 * Covers the page while it is not known whether the person in front of it is still the one it
 * belongs to. The page stays mounted, so the same person continues where they were, but nothing of
 * it can be seen, read out or used. A modal dialog of its own also covers dialogs, menus and
 * sheets that are open.
 */
export function Withheld({
  silent,
  failed,
  checking,
  retry,
}: {
  /** There is reason for doubt, or no telling when it ends. Otherwise what plays goes on. */
  silent: boolean
  failed?: boolean
  checking?: boolean
  retry?: () => void
}) {
  const ref = useRef<HTMLDialogElement>(null)
  const button = useRef<HTMLButtonElement>(null)
  // Until the end: another look at the tab starts without a failure, but settles nothing.
  const [quiet, setQuiet] = useState(silent)
  if (silent && !quiet) setQuiet(true)
  useLayoutEffect(() => {
    const cover = ref.current!
    // Before anything is hidden, because that takes the focus away.
    const focused = document.activeElement
    const show = () => cover.isConnected && !cover.open && cover.showModal()
    show()
    document.documentElement.dataset.withheld = ''
    // The page waits: no shortcuts, no scrolling, and neither Escape nor Back closes the cover.
    const typed = (event: KeyboardEvent) => {
      event.stopImmediatePropagation()
      const used =
        event.key === 'Tab' || (event.target === button.current && /^( |Enter)$/.test(event.key))
      const browser = event.ctrlKey || event.metaKey || event.altKey || /^F\d/.test(event.key)
      if (!used && !browser) event.preventDefault()
    }
    const keep = (event: Event) => event.preventDefault()
    window.addEventListener('keydown', typed, true)
    cover.addEventListener('cancel', keep)
    cover.addEventListener('close', show)
    cover.addEventListener('wheel', keep, { passive: false })
    cover.addEventListener('touchmove', keep, { passive: false })
    return () => {
      window.removeEventListener('keydown', typed, true)
      cover.removeEventListener('close', show)
      delete document.documentElement.dataset.withheld
      cover.close()
      // Not every browser gives it back, and some scroll there.
      if (focused instanceof HTMLElement && focused.isConnected && focused !== document.body)
        focused.focus({ preventScroll: true })
    }
  }, [])
  useLayoutEffect(() => {
    if (!quiet) return
    const players = [...document.querySelectorAll<HTMLMediaElement>('video, audio')]
    const paused = new Set<HTMLMediaElement>()
    const silence = (player: HTMLMediaElement) => {
      paused.add(player)
      player.pause()
    }
    for (const player of players) if (!player.paused) silence(player)
    const started = (event: Event) => silence(event.target as HTMLMediaElement)
    document.addEventListener('play', started, true)
    for (const frame of document.querySelectorAll<HTMLIFrameElement>(
      'iframe[src*="enablejsapi=1"]'
    ))
      frame.contentWindow?.postMessage(
        JSON.stringify({ event: 'command', func: 'pauseVideo', args: [] }),
        new URL(frame.src).origin
      )
    // The lock screen and a floating video show titles as well.
    const media = navigator.mediaSession
    const metadata = media?.metadata
    if (media) media.metadata = null
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
    if (document.pictureInPictureElement) void document.exitPictureInPicture().catch(() => {})
    return () => {
      document.removeEventListener('play', started, true)
      // By then a page of someone else is gone, and its players with it.
      queueMicrotask(() => {
        if (metadata && players.some((player) => player.isConnected)) media.metadata = metadata
        for (const player of paused) if (player.isConnected) void player.play().catch(() => {})
      })
    }
  }, [quiet])
  useEffect(() => {
    if (failed) button.current?.focus()
  }, [failed])
  return (
    <dialog ref={ref} className="withheld" aria-label="Checking who is signed in">
      <Brand />
      {failed ? (
        <>
          <p role="alert">
            {checking
              ? 'Trying again…'
              : 'Couldn’t check who is signed in, so this page stays hidden.'}
          </p>
          <button ref={button} aria-disabled={checking} onClick={() => !checking && retry?.()}>
            Retry
          </button>
        </>
      ) : (
        <p role="status">Checking who is signed in…</p>
      )}
    </dialog>
  )
}
