import { useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { Clapperboard, X } from 'lucide-react'

export function TrailerButton({
  videoKey,
  title,
}: {
  videoKey?: string | null
  title?: string | null
}) {
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLDialogElement>(null)
  const valid = videoKey && /^[a-zA-Z0-9_-]{6,32}$/.test(videoKey)
  useLayoutEffect(() => {
    const dialog = ref.current
    if (!dialog || !open) return
    dialog.showModal()
    return () => dialog.close()
  }, [open, valid])
  if (!valid) return null
  const label = title ? title + ' trailer' : 'Trailer'
  return (
    <>
      <button
        className="detail-trailer-button"
        aria-label="Trailer"
        title="Trailer"
        aria-haspopup="dialog"
        onClick={() => setOpen(true)}
      >
        <Clapperboard />
        <span>Trailer</span>
      </button>
      {open &&
        createPortal(
          <dialog
            ref={ref}
            className="trailer-player"
            aria-label={label}
            onCancel={(e) => {
              e.preventDefault()
              setOpen(false)
            }}
            onClick={(e) => {
              if (e.target !== e.currentTarget) return
              const r = e.currentTarget.getBoundingClientRect()
              if (
                e.clientX < r.left ||
                e.clientX > r.right ||
                e.clientY < r.top ||
                e.clientY > r.bottom
              )
                setOpen(false)
            }}
          >
            <div className="trailer-heading">
              <Clapperboard />
              <strong>{title || 'Trailer'}</strong>
              <button
                type="button"
                className="icon"
                aria-label="Close trailer"
                onClick={() => setOpen(false)}
              >
                <X />
              </button>
            </div>
            <iframe
              title={label}
              src={
                'https://www.youtube-nocookie.com/embed/' +
                videoKey +
                '?autoplay=1&playsinline=1&rel=0'
              }
              allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
              allowFullScreen
              referrerPolicy="strict-origin-when-cross-origin"
            />
          </dialog>,
          document.body
        )}
    </>
  )
}
