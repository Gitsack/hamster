import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useQuery } from '@tanstack/react-query'
import {
  ChevronLeft,
  ChevronRight,
  Download,
  List,
  Maximize2,
  Minimize2,
  SlidersHorizontal,
  X,
} from 'lucide-react'
import type { Api } from './api'
import { ApiError } from './apiError'
import EpubBook from './EpubBook'
import { savedText, type Epub, type TextView } from './epub'
import type { ItemDetail } from './types'
import { artworkUrl } from './artwork'
import { useBookmark } from './Player'
import { ReportItem } from './ReportProblem'
import { preference } from './preferences'
import {
  isEpub,
  keyTurn,
  savedView,
  sideTurn,
  tapTurn,
  turned,
  type Turn,
  type View,
} from './reader'
import { Choice, TextOptions } from './ReaderControls'
import { useSwipe } from './useSwipe'
import './reader.css'

/** Pages fetched before the reader needs them. */
const AHEAD = 2

type Props = { file: string; item: ItemDetail; request: Api; report?: boolean; close: () => void }

export default function Reader({ file, item, request, report, close }: Props) {
  const dialog = useRef<HTMLDialogElement>(null)
  const frame = useRef<HTMLDivElement>(null)
  const { ready, page: bookmark, place, save, savePlace } = useBookmark(file)
  const epub = isEpub(item.file?.path)
  const path = 'playback/book/' + encodeURIComponent(file) + (epub ? '/epub' : '/pages')
  const book = useQuery({
    queryKey: ['book-pages', file],
    queryFn: ({ signal }) => request<{ pages: number } | Epub>(path, undefined, signal),
    staleTime: Infinity,
  })
  // One choice per series, so a manga and a webtoon keep their own layout.
  const key = 'reader.' + (item.creator?.id ?? item.id)
  const [view, setView] = useState(() => savedView(item.kind, preference(key)))
  // Ebooks share one look, whoever wrote them.
  const [text, setText] = useState(() => savedText(preference('reader.text')))
  const paper = text.paper ?? displayMode()
  const [contents, setContents] = useState(false)
  const [chapter, setChapter] = useState<string>()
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
  function changeText(next: Partial<TextView>) {
    const value = { ...text, ...next }
    setText(value)
    preference('reader.text', JSON.stringify(value))
  }
  const total = book.data && 'pages' in book.data ? book.data.pages : 0
  const chapters = book.data && 'chapters' in book.data ? book.data : undefined
  // Trying again cannot repair or unlock a file.
  const hopeless = book.error instanceof ApiError && [413, 422].includes(book.error.status)
  return createPortal(
    <dialog
      ref={dialog}
      className="reader"
      aria-label={'Reading ' + item.title}
      onCancel={(event) => {
        if (event.target !== event.currentTarget) return
        event.preventDefault()
        if (contents) setContents(false)
        else close()
      }}
      onKeyDown={(event) => {
        // Tab always reaches the controls, also after a tap has hidden them.
        if (event.key === 'Tab' && !controls) setControls(true)
      }}
    >
      {/* A dialog itself cannot go full screen. */}
      <div
        className={'reader-frame' + (chapters ? ' overlaid' : '')}
        data-paper={epub ? paper : undefined}
        ref={frame}
      >
        <div className="reader-over">
          {controls && (
            <div className="reader-bar">
              <button
                className="icon"
                aria-label="Close reader"
                title="Close (Esc)"
                onClick={close}
              >
                <X />
              </button>
              <div className="reader-title">
                <strong title={item.title}>{item.title}</strong>
                {(chapter || item.creator) && <small>{chapter ?? item.creator!.title}</small>}
              </div>
              {report && <ReportItem compact request={request} item={item} section="books" />}
              {chapters && (
                <button
                  className="icon"
                  aria-label="Contents"
                  title="Contents"
                  aria-expanded={contents}
                  onClick={() => {
                    setOptions(false)
                    setContents(!contents)
                  }}
                >
                  <List />
                </button>
              )}
              <button
                className="icon"
                aria-label="Reading options"
                title="Reading options"
                aria-expanded={options}
                onClick={() => {
                  setContents(false)
                  setOptions(!options)
                }}
              >
                <SlidersHorizontal />
              </button>
              {document.fullscreenEnabled && (
                <button
                  className="icon"
                  aria-label={full ? 'Exit full screen' : 'Full screen'}
                  title={full ? 'Exit full screen' : 'Full screen'}
                  onClick={() => {
                    const done = full
                      ? document.exitFullscreen()
                      : frame.current!.requestFullscreen()
                    done.catch(() => {})
                  }}
                >
                  {full ? <Minimize2 /> : <Maximize2 />}
                </button>
              )}
            </div>
          )}
          {controls && options && epub && (
            <div className="reader-options">
              <TextOptions view={text} paper={paper} change={changeText} />
            </div>
          )}
          {controls && options && !epub && (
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
        </div>
        {book.error ? (
          <div className="reader-notice">
            <p role="alert">{book.error.message}</p>
            <div className="reader-choice">
              {!hopeless && <button onClick={() => void book.refetch()}>Retry</button>}
              {item.downloadUrl && (
                <a className="download" href={item.downloadUrl} download>
                  <Download /> Download
                </a>
              )}
            </div>
          </div>
        ) : chapters && ready ? (
          <EpubBook
            file={file}
            book={chapters}
            view={text}
            request={request}
            start={place}
            save={savePlace}
            controls={controls}
            toggle={() => {
              if (contents) return setContents(false)
              setOptions(false)
              setControls(!controls)
            }}
            contents={contents}
            setContents={setContents}
            reading={setChapter}
          />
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

/** The display mode Hamster itself shows. */
function displayMode() {
  const mode = document.documentElement.dataset.theme
  if (mode === 'dark' || mode === 'light') return mode
  return matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'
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

  const swipe = useSwipe(!strip, rtl, turn)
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
        {...swipe}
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
