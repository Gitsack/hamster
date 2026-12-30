import { useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { Clapperboard, X } from 'lucide-react'
import type { Api } from './api'
import { useExtras } from './useExtras'

function validKey(key?: string | null): key is string {
  return !!key && /^[a-zA-Z0-9_-]{6,32}$/.test(key)
}

function TrailerDialog({
  title,
  close,
  children,
}: {
  title?: string | null
  close: () => void
  children: ReactNode
}) {
  const ref = useRef<HTMLDialogElement>(null)
  useLayoutEffect(() => {
    const dialog = ref.current!
    dialog.showModal()
    return () => dialog.close()
  }, [])
  return createPortal(
    <dialog
      ref={ref}
      className="trailer-player"
      aria-label={title ? title + ' trailer' : 'Trailer'}
      onCancel={(e) => {
        e.preventDefault()
        close()
      }}
      onClick={(e) => {
        if (e.target !== e.currentTarget) return
        const r = e.currentTarget.getBoundingClientRect()
        if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom)
          close()
      }}
    >
      <div className="trailer-heading">
        <Clapperboard />
        <strong>{title || 'Trailer'}</strong>
        <button type="button" className="icon" aria-label="Close trailer" onClick={close}>
          <X />
        </button>
      </div>
      {children}
    </dialog>,
    document.body
  )
}

function TrailerFrame({ videoKey, title }: { videoKey: string; title?: string | null }) {
  return (
    <iframe
      title={title ? title + ' trailer' : 'Trailer'}
      src={'https://www.youtube-nocookie.com/embed/' + videoKey + '?autoplay=1&playsinline=1&rel=0&enablejsapi=1'}
      allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
      allowFullScreen
      referrerPolicy="strict-origin-when-cross-origin"
    />
  )
}

export function TrailerButton({
  videoKey,
  title,
}: {
  videoKey?: string | null
  title?: string | null
}) {
  const [open, setOpen] = useState(false)
  if (!validKey(videoKey)) return null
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
      {open && (
        <TrailerDialog title={title} close={() => setOpen(false)}>
          <TrailerFrame videoKey={videoKey} title={title} />
        </TrailerDialog>
      )}
    </>
  )
}

type PreviewProps = {
  request: Api
  section: 'movies' | 'tvshows'
  id: string
  title: string
  openDetails: () => void
}

// Mount only after a click. A shelf of posters should not fetch a shelf of trailers.
function LoadTrailer({ request, section, id, title, openDetails }: PreviewProps) {
  const extras = useExtras(request, section === 'movies' ? 'movie' : 'tv', id)
  const key = extras.data?.key
  if (validKey(key)) return <TrailerFrame videoKey={key} title={title} />
  return (
    <div className="trailer-fallback">
      {extras.isFetching ? (
        <p role="status">Finding trailer…</p>
      ) : (
        <>
          <p role="status">
            {extras.error ? 'Couldn’t load the trailer.' : 'No trailer available.'}
          </p>
          {extras.data?.overview && <p>{extras.data.overview}</p>}
          <div>
            {extras.error && <button onClick={() => void extras.refetch()}>Retry</button>}
            <button onClick={openDetails}>View details</button>
          </div>
        </>
      )}
    </div>
  )
}

export function CoverPreview(props: PreviewProps) {
  const [open, setOpen] = useState(false)
  if (!/^[1-9]\d{0,8}$/.test(props.id)) return null
  return (
    <>
      <button
        className="cover-preview"
        aria-label="Preview trailer"
        aria-description={props.title}
        title={'Preview trailer · ' + props.title}
        aria-haspopup="dialog"
        onClick={() => setOpen(true)}
      >
        <Clapperboard />
      </button>
      {open && (
        <TrailerDialog title={props.title} close={() => setOpen(false)}>
          <LoadTrailer
            {...props}
            openDetails={() => {
              setOpen(false)
              props.openDetails()
            }}
          />
        </TrailerDialog>
      )}
    </>
  )
}
