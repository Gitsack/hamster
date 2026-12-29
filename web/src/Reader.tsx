import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useQuery } from '@tanstack/react-query'
import { ChevronLeft, ChevronRight, Maximize2, Minimize2, SlidersHorizontal, X } from 'lucide-react'
import type { Api } from './api'
import type { ItemDetail } from './types'
import { artworkUrl } from './artwork'
import { useBookmark } from './Player'
import { ReportItem } from './ReportProblem'
import { preference } from './preferences'
import { keyTurn, savedView, sideTurn, tapTurn, turned, type Turn, type View } from './reader'
import './reader.css'

/** Pages fetched before the reader needs them. */
const AHEAD = 2

type Props = { file: string; item: ItemDetail; request: Api; report?: boolean; close: () => void }

export default function Reader({ file, item, request, report, close }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  const frame = useRef<HTMLDivElement>(null)
  const { ready, page: bookmark, save } = useBookmark(file)
  const path = 'playback/book/' + encodeURIComponent(file) + '/pages'
  const book = useQuery({
    queryKey: ['book-pages', file],
    queryFn: ({ signal }) => request<{ pages: number }>(path, undefined, signal),
    staleTime: Infinity,
  })
  // One choice per series, so a manga and a webtoon keep their own layout.
  const key = 'reader.' + (item.creator?.id ?? item.id)
  const [view, setView] = useState(() => savedView(item.kind, preference(key)))
  const [controls, setControls] = useState(true)
  const [options, setOptions] = useState(false)
  const [full, setFull] = useState(false)
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])
  useEffect(() => {
    const change = () => setFull(!!document.fullscreenElement)
    document.addEventListener('fullscreenchange', change)
    return () => document.removeEventListener('fullscreenchange', change)
  }, [])
  function change(next: Partial<View>) {
    const value = { ...view, ...next }
    setView(value)
    preference(key, JSON.stringify(value))
  }
  const total = book.data?.pages ?? 0
  return createPortal(
    <dialog
      ref={dialog}
      className="reader"
      aria-label={'Reading ' + item.title}
      onCancel={(event) => {
        if (event.target !== event.currentTarget) return
        event.preventDefault()
        close()
      }}
      onKeyDown={(event) => {
        // Tab always reaches the controls, also after a tap has hidden them.
        if (event.key === 'Tab' && !controls) setControls(true)
      }}
    >
      {/* A dialog itself cannot go full screen. */}
      <div className="reader-frame" ref={frame}>
        {controls && (
          <div className="reader-bar">
            <button className="icon" aria-label="Close reader" title="Close (Esc)" onClick={close}>
              <X />
            </button>
            <div className="reader-title">
              <strong title={item.title}>{item.title}</strong>
              {item.creator && <small>{item.creator.title}</small>}
            </div>
            {report && <ReportItem compact request={request} item={item} section="books" />}
            <button
              className="icon"
              aria-label="Reading options"
              title="Reading options"
              aria-expanded={options}
              onClick={() => setOptions(!options)}
            >
              <SlidersHorizontal />
            </button>
            {document.fullscreenEnabled && (
              <button
                className="icon"
                aria-label={full ? 'Exit full screen' : 'Full screen'}
                title={full ? 'Exit full screen' : 'Full screen'}
                onClick={() => {
                  const done = full ? document.exitFullscreen() : frame.current!.requestFullscreen()
                  done.catch(() => {})
                }}
              >
                {full ? <Minimize2 /> : <Maximize2 />}
              </button>
            )}
          </div>
        )}
        {controls && options && (
          <div className="reader-options">
            <Choice
              label="Layout"
              value={view.layout}
              choices={{ pages: 'Pages', strip: 'Vertical strip' }}
              pick={(layout) => change({ layout })}
            />
            {view.layout === 'pages' && (
              <>
                <Choice
                  label="Direction"
                  value={view.rtl ? 'rtl' : 'ltr'}
                  choices={{ ltr: 'Left to right', rtl: 'Right to left' }}
                  pick={(direction) => change({ rtl: direction === 'rtl' })}
                />
                <Choice
                  label="Fit"
                  value={view.fit}
                  choices={{ page: 'Whole page', width: 'Width' }}
                  pick={(fit) => change({ fit })}
                />
              </>
            )}
          </div>
        )}
        {book.error ? (
          <div className="reader-notice">
            <p role="alert">{book.error.message}</p>
            <button onClick={() => void book.refetch()}>Retry</button>
          </div>
        ) : total && ready ? (
          <Book
            src={(page) => artworkUrl('/api/v1/' + path + '/' + page)!}
            view={view}
            total={total}
            start={Math.min(total, bookmark ?? 1)}
            save={save}
            controls={controls}
            toggle={() => setControls(!controls)}
          />
        ) : (
          <p className="reader-notice" role="status">
            Opening…
          </p>
        )}
      </div>
    </dialog>,
    document.body
  )
}

function Choice<T extends string>({
  label,
  value,
  choices,
  pick,
}: {
  label: string
  value: T
  choices: Record<T, string>
  pick: (value: T) => void
}) {
  return (
    <div className="reader-choice">
      <span>{label}</span>
      <div className="toggle" role="group" aria-label={label}>
        {(Object.keys(choices) as T[]).map((key) => (
          <button key={key} aria-pressed={key === value} onClick={() => pick(key)}>
            {choices[key]}
          </button>
        ))}
      </div>
    </div>
  )
}

function Book({
  src,
  view,
  total,
  start,
  save,
  controls,
  toggle,
}: {
  src: (page: number) => string
  view: View
  total: number
  start: number
  save: (page: number, total: number) => void
  controls: boolean
  toggle: () => void
}) {
  const stage = useRef<HTMLDivElement>(null)
  const [page, setPage] = useState(start)
  const [drag, setDrag] = useState<number>()
  const strip = view.layout === 'strip'
  const rtl = view.rtl && !strip
  const saved = useRef(start)
  useEffect(() => {
    if (saved.current === page) return
    saved.current = page
    save(page, total)
  }, [page, total, save])
  useEffect(() => stage.current!.focus(), [])

  const go = useCallback(
    (to: number) => {
      setPage(to)
      if (strip) stage.current!.children[to - 1]?.scrollIntoView()
    },
    [strip]
  )
  const turn = useCallback((by: Turn) => go(turned(page, by, total)), [go, page, total])
  // Keep the place when the layout changes, and open the strip at the saved page.
  const place = useRef(page)
  place.current = page
  useLayoutEffect(() => {
    if (strip) stage.current!.children[place.current - 1]?.scrollIntoView()
  }, [strip])
  useLayoutEffect(() => {
    if (!strip) stage.current!.scrollTop = 0
  }, [strip, page])
  useEffect(() => {
    if (strip) return
    for (let next = page + 1; next <= Math.min(total, page + AHEAD); next++)
      new Image().src = src(next)
    // src depends only on the file, which remounts the reader.
  }, [strip, page, total])

  useEffect(() => {
    function key(event: KeyboardEvent) {
      if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return
      const target = event.target as HTMLElement
      if (target.closest('input')) return
      let by = keyTurn(event.key, rtl)
      if (!strip && !target.closest('button') && [' ', 'PageDown', 'PageUp'].includes(event.key)) {
        const node = stage.current!
        const back = event.key === 'PageUp' || (event.key === ' ' && event.shiftKey)
        const edge = back
          ? node.scrollTop <= 1
          : node.scrollTop + node.clientHeight >= node.scrollHeight - 1
        // A page wider than the window scrolls first and turns at its end.
        if (!edge) {
          event.preventDefault()
          node.scrollBy({ top: (back ? -0.9 : 0.9) * node.clientHeight })
          return
        }
        by = back ? 'previous' : 'next'
      }
      if (!by) return
      event.preventDefault()
      turn(by)
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [turn, rtl, strip])

  function follow() {
    if (!strip) return
    const node = stage.current!
    if (node.scrollTop + node.clientHeight >= node.scrollHeight - 2) return setPage(total)
    // The page a little below the top edge is the one being read.
    const line = node.scrollTop + node.clientHeight * 0.1
    let current = 1
    for (const child of node.children) {
      if ((child as HTMLElement).offsetTop > line) break
      current = Number((child as HTMLElement).dataset.page)
    }
    setPage(current)
  }
  const side = (where: 'left' | 'right') => {
    const by = sideTurn(where, rtl)
    const Icon = where === 'left' ? ChevronLeft : ChevronRight
    return (
      <button
        className="icon"
        aria-label={by === 'next' ? 'Next page' : 'Previous page'}
        aria-disabled={by === 'next' ? page === total : page === 1}
        onClick={() => turn(by)}
      >
        <Icon />
      </button>
    )
  }
  const shown = drag ?? page
  function commit() {
    if (drag === undefined) return
    setDrag(undefined)
    go(drag)
  }
  return (
    <>
      <div
        ref={stage}
        tabIndex={-1}
        className={'reader-stage ' + (strip ? 'strip' : 'fit-' + view.fit)}
        onScroll={follow}
        onClick={(event) => {
          if ((event.target as Element).closest('button')) return
          const box = event.currentTarget.getBoundingClientRect()
          const by = strip ? undefined : tapTurn(event.clientX - box.left, box.width, rtl)
          if (by) turn(by)
          else toggle()
        }}
      >
        {strip ? (
          Array.from({ length: total }, (_, index) => (
            <Page
              key={index}
              number={index + 1}
              total={total}
              src={src(index + 1)}
              wanted={index + 1 >= page - 1 && index + 1 <= page + AHEAD}
              stage={stage}
            />
          ))
        ) : (
          <Page key={page} number={page} total={total} src={src(page)} wanted />
        )}
      </div>
      {controls && (
        <div className="reader-bar reader-pages">
          {side('left')}
          <input
            type="range"
            dir={rtl ? 'rtl' : 'ltr'}
            aria-label="Page"
            aria-valuetext={'Page ' + shown + ' of ' + total}
            min={1}
            max={total}
            value={shown}
            onChange={(event) => setDrag(Number(event.target.value))}
            onPointerUp={commit}
            onKeyUp={commit}
            onBlur={commit}
          />
          <span aria-live="polite">
            {shown} / {total}
          </span>
          {side('right')}
        </div>
      )}
    </>
  )
}

function Page({
  number,
  total,
  src,
  wanted,
  stage,
}: {
  number: number
  total: number
  src: string
  wanted: boolean
  /** The scrolling strip. Pages above the fold must not push the text away as they load. */
  stage?: React.RefObject<HTMLDivElement | null>
}) {
  const box = useRef<HTMLDivElement>(null)
  // Keep a loaded page of the strip instead of fetching it again on the way back.
  const [load, setLoad] = useState(wanted)
  if (wanted && !load) setLoad(true)
  const [state, setState] = useState<'loading' | 'done' | 'failed'>('loading')
  const [attempt, setAttempt] = useState(0)
  return (
    <div
      ref={box}
      className="reader-page"
      data-page={number}
      aria-busy={load && state === 'loading'}
    >
      {load && state !== 'failed' && (
        <img
          key={attempt}
          src={src}
          alt={'Page ' + number + ' of ' + total}
          draggable={false}
          decoding="async"
          onLoad={(event) => {
            const { naturalWidth, naturalHeight } = event.currentTarget
            const node = box.current!
            const scroller = stage?.current
            const above = scroller && node.offsetTop + node.offsetHeight <= scroller.scrollTop
            const before = node.offsetHeight
            if (scroller) node.style.aspectRatio = naturalWidth + ' / ' + naturalHeight
            if (above) scroller.scrollTop += node.offsetHeight - before
            setState('done')
          }}
          onError={() => setState('failed')}
        />
      )}
      {state === 'failed' && (
        <div className="reader-notice">
          <p role="alert">Page {number} could not be loaded.</p>
          <button
            onClick={() => {
              setAttempt(attempt + 1)
              setState('loading')
            }}
          >
            Retry
          </button>
        </div>
      )}
    </div>
  )
}
