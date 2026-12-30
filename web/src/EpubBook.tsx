import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import { useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { ChevronLeft, ChevronRight, Undo2 } from 'lucide-react'
import type { Api } from './api'
import {
  atPercent,
  headingAt,
  lineHeights,
  memberPath,
  parsePlace,
  percentAt,
  placeText,
  type Epub,
  type Place,
  type TextView,
} from './epub'
import { chapterStyles, cleanChapter, Flow, parseChapter, safeSheet, type Chapter } from './epubDom'
import { keyTurn, sideTurn, tapTurn, type Turn } from './reader'
import { useSwipe } from './useSwipe'

type Props = {
  file: string
  book: Epub
  view: TextView
  request: Api
  start?: string
  /** `turned` is when the reader got to this place, which may be long before it is saved. */
  save: (percent: number, place: string, ended: boolean, turned: number) => void
  controls: boolean
  toggle: () => void
  contents: boolean
  setContents: (open: boolean) => void
  /** The bar names the chapter while it covers the running title. */
  reading: (title: string) => void
}
/** Where to open a chapter: a character, a share of it, an anchor or its last page. */
type Target = { offset: number } | { share: number } | { anchor?: string } | 'end'

/** The markup and stylesheets of a chapter, still untrusted. */
function chapterQuery(cache: QueryClient, request: Api, root: string, path: string) {
  const text = (member: string, signal?: AbortSignal) =>
    request<{ text: string }>(root + '/text/' + memberPath(member), undefined, signal)
  return {
    queryKey: ['epub-chapter', root, path],
    staleTime: Infinity,
    gcTime: 60000,
    queryFn: async ({ signal }: { signal: AbortSignal }) => {
      const source = parseChapter((await text(path, signal)).text)
      const styles = await Promise.all(
        chapterStyles(source, path).map((style) =>
          style.path === undefined
            ? (style.text ?? '')
            : cache
                .fetchQuery({
                  queryKey: ['epub-style', root, style.path],
                  staleTime: Infinity,
                  queryFn: () => text(style.path!).then((reply) => reply.text),
                })
                // A missing stylesheet must not keep anyone from reading.
                .catch(() => '')
        )
      )
      return { source, styles }
    },
  }
}

export default function EpubBook(props: Props) {
  const {
    file,
    book,
    view,
    request,
    start,
    save,
    controls,
    toggle,
    contents,
    setContents,
    reading,
  } = props
  const root = 'playback/book/' + encodeURIComponent(file) + '/epub'
  const cache = useQueryClient()
  const stage = useRef<HTMLDivElement>(null)
  const host = useRef<HTMLDivElement>(null)
  const end = useRef<HTMLElement>(null)
  const flow = useRef<Flow>(null)
  const links = useRef<Chapter['links']>(null)
  const last = book.chapters.length - 1
  const [place, setPlace] = useState<Place>(() => {
    const saved = parsePlace(start)
    return saved && saved.chapter <= last ? saved : { chapter: 0, offset: 0 }
  })
  const now = useRef(place)
  now.current = place
  const target = useRef<Target>({ offset: place.offset })
  // The chapter whose text is on the screen. Another one may still be loading.
  const [shown, setShown] = useState<number>()
  const [ended, setEnded] = useState(false)
  const [back, setBack] = useState<Place>()
  const [drag, setDrag] = useState<number>()
  const { rtl } = book
  const paged = view.layout === 'pages'
  const path = book.chapters[place.chapter].path
  const chapter = useQuery(chapterQuery(cache, request, root, path))
  const following = book.chapters[place.chapter + 1]?.path
  useEffect(() => {
    if (chapter.data && following)
      void cache.prefetchQuery(chapterQuery(cache, request, root, following))
  }, [chapter.data, following, cache, request, root])

  /** Takes over where the text now stands. A character that was asked for is kept: opening a book
      on a larger screen must not move its place back to the start of the larger page. */
  const settle = useCallback(
    (asked?: number) => {
      const { chapter } = now.current
      flow.current!.links()
      setPlace({ chapter, offset: asked ?? flow.current!.offset() })
      setEnded(chapter === last && flow.current!.atEnd)
    },
    [last]
  )
  /** Shows a target and returns its character, which the end of a chapter does not have. */
  const aim = useCallback((to: Target) => {
    const text = flow.current!
    if (to === 'end') return void text.toEnd()
    const offset =
      'offset' in to
        ? to.offset
        : 'share' in to
          ? Math.floor(text.length * to.share)
          : (to.anchor && text.anchor(to.anchor)) || 0
    text.seek(offset)
    return offset
  }, [])
  const go = useCallback(
    (to: number, where: Target) => {
      if (to === now.current.chapter && shown === to) {
        target.current = where
        settle(aim(where))
        return
      }
      target.current = where
      setPlace({ chapter: to, offset: 0 })
      setShown(undefined)
      setEnded(false)
    },
    [aim, settle, shown]
  )
  const turn = useCallback(
    (by: Turn) => {
      if (by === 'first') return go(0, { offset: 0 })
      if (by === 'last') return go(last, 'end')
      if (shown === undefined) return
      const step = by === 'next' ? 1 : -1
      if (flow.current!.step(step < 0)) {
        target.current = { offset: 0 }
        return settle()
      }
      const to = now.current.chapter + step
      if (to >= 0 && to <= last) go(to, step < 0 ? 'end' : { offset: 0 })
    },
    [go, last, settle, shown]
  )

  const opened = useRef(false)
  const look = useRef(view)
  look.current = view
  useLayoutEffect(() => {
    if (!chapter.data) return
    const { source, styles } = chapter.data
    const text = (flow.current ??= new Flow(stage.current!, host.current!, end.current!))
    const clean = cleanChapter(source, path, (member) => {
      return '/api/v1/' + root + '/image/' + memberPath(member)
    })
    links.current = clean.links
    text.show(clean.body, styles.map(safeSheet))
    text.layout(look.current)
    setShown(now.current.chapter)
    settle(aim(target.current))
    // Someone turning pages with a button keeps it.
    if (!opened.current || !document.activeElement?.closest('.reader-bar'))
      stage.current!.focus({ preventScroll: true })
    opened.current = true
    // A book may list one file twice in a row, which only the chapter number tells apart.
  }, [chapter.data, place.chapter, path, root, aim, settle])

  // Text size, screen size and late pictures move the pages. The place in the text stays.
  const relayout = useCallback(() => {
    if (!flow.current) return
    flow.current.layout(look.current)
    // Until the reader turns a page, pictures still loading must not move an anchor or the end.
    if (target.current === 'end') flow.current.toEnd()
    else flow.current.seek(now.current.offset)
    flow.current.links()
    setEnded(now.current.chapter === last && flow.current.atEnd)
  }, [last])
  useLayoutEffect(() => {
    if (shown !== undefined) relayout()
  }, [view, shown, relayout])
  useEffect(() => {
    let frame = 0
    const later = () => {
      cancelAnimationFrame(frame)
      frame = requestAnimationFrame(relayout)
    }
    const watch = new ResizeObserver(later)
    watch.observe(stage.current!)
    const node = stage.current!
    // Load events do not bubble, but they can be captured on the way down.
    node.addEventListener('load', later, true)
    const shadow = host.current!.shadowRoot
    shadow?.addEventListener('load', later, true)
    return () => {
      cancelAnimationFrame(frame)
      watch.disconnect()
      node.removeEventListener('load', later, true)
      shadow?.removeEventListener('load', later, true)
    }
  }, [relayout, shown])

  const anchorAt = (anchor: string) => flow.current?.anchor(anchor)
  const heading = useMemo(
    () => headingAt(book.contents, place, shown === place.chapter ? anchorAt : () => undefined),
    [book.contents, place, shown]
  )
  const title = book.contents[heading]?.title ?? 'Section ' + (place.chapter + 1)
  useEffect(() => reading(title), [reading, title])
  const length = shown === place.chapter ? flow.current?.length : 0
  const exact = percentAt(book.chapters, place.chapter, length ? place.offset / length : 0)
  const percent = ended ? 100 : Math.min(99, Math.floor(exact))

  const saved = useRef(placeText(place))
  const reached = useRef({ text: saved.current, turned: Date.now() })
  const wanted = useRef<() => void>(undefined)
  useEffect(() => {
    // Late pictures or a smaller window can take back that the last page was reached.
    const text = placeText(place)
    if (reached.current.text !== text) reached.current = { text, turned: Date.now() }
    const { turned } = reached.current
    const state = text + (ended ? ' ended' : '')
    if (shown === undefined || saved.current === state) return
    const write = () => {
      wanted.current = undefined
      saved.current = state
      const begun = place.chapter > 0 || place.offset > 0
      // The first and the last page leave nothing to continue.
      save(Math.max(1, percent), text, ended || !begun, turned)
    }
    wanted.current = write
    const timer = setTimeout(write, 300)
    return () => clearTimeout(timer)
    // save changes with every render and always writes to the same place.
  }, [place, percent, ended, shown])
  useEffect(() => {
    const flush = () => wanted.current?.()
    addEventListener('pagehide', flush)
    return () => {
      removeEventListener('pagehide', flush)
      flush()
    }
  }, [])

  useEffect(() => {
    function key(event: KeyboardEvent) {
      if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return
      const node = event.target as HTMLElement
      if (node.closest('input, .reader-contents')) return
      let by = keyTurn(event.key, rtl)
      if (!node.closest('button')) {
        if (event.key === 'PageDown' || (event.key === ' ' && !event.shiftKey)) by = 'next'
        if (event.key === 'PageUp' || (event.key === ' ' && event.shiftKey)) by = 'previous'
      }
      if (!by) return
      event.preventDefault()
      turn(by)
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  }, [turn, rtl])
  const swipe = useSwipe(paged, rtl, turn)

  function follow(path: string, anchor?: string) {
    const to = book.chapters.findIndex((c) => c.path === path)
    if (to < 0) return
    setBack(place)
    go(to, { anchor })
  }
  function click(event: React.MouseEvent<HTMLDivElement>) {
    const [inner] = event.nativeEvent.composedPath()
    const link = inner instanceof Element ? inner.closest('a') : null
    if (link) {
      event.preventDefault()
      const to = links.current?.get(link)
      if (to) follow(to.path, to.anchor)
      return
    }
    if (inner instanceof Element && inner.closest('button')) return
    // The end of selecting text is not a tap.
    if (getSelection()?.type === 'Range') return
    const box = event.currentTarget.getBoundingClientRect()
    const by = paged && tapTurn(event.clientX - box.left, box.width, rtl)
    if (by) turn(by)
    else toggle()
  }
  const side = (where: 'left' | 'right') => {
    const by = sideTurn(where, rtl)
    const Icon = where === 'left' ? ChevronLeft : ChevronRight
    const stop = by === 'next' ? ended : !place.chapter && !place.offset
    return (
      <button
        className="icon"
        aria-label={by === 'next' ? 'Next page' : 'Previous page'}
        aria-disabled={stop}
        onClick={() => turn(by)}
      >
        <Icon />
      </button>
    )
  }
  const at = drag ?? percent
  function commit() {
    if (drag === undefined) return
    setDrag(undefined)
    if (drag >= 100) return go(last, 'end')
    const { chapter, share } = atPercent(book.chapters, drag)
    go(chapter, { share })
  }
  const undo = back && (
    <button
      className="reader-back"
      onClick={() => {
        setBack(undefined)
        go(back.chapter, { offset: back.offset })
        stage.current!.focus({ preventScroll: true })
      }}
    >
      <Undo2 /> Go back
    </button>
  )
  return (
    <>
      <div className="reader-running" aria-hidden={controls}>
        <span>{title}</span>
      </div>
      <div
        ref={stage}
        tabIndex={-1}
        role="document"
        aria-label={title}
        aria-busy={shown === undefined}
        dir={rtl ? 'rtl' : 'ltr'}
        className={'reader-stage reader-text ' + (paged ? 'paged' : 'scrolling')}
        onScroll={() => {
          if (shown !== undefined && flow.current?.scrolled()) {
            target.current = { offset: 0 }
            settle()
          }
        }}
        onClick={click}
        {...swipe}
      >
        <div
          ref={host}
          className="reader-flow"
          lang={book.language ?? undefined}
          style={{
            visibility: shown === undefined ? 'hidden' : undefined,
            fontSize: view.size,
            lineHeight: lineHeights[view.spacing],
            fontFamily: `var(--reading-${view.font})`,
          }}
        />
        <i ref={end} className="reader-end" aria-hidden="true" />
        {!paged && shown !== undefined && place.chapter < last && (
          <button className="reader-next" onClick={() => go(place.chapter + 1, { offset: 0 })}>
            Next chapter
          </button>
        )}
        {shown === undefined &&
          (chapter.error ? (
            <div className="reader-notice">
              <p role="alert">{chapter.error.message}</p>
              <button onClick={() => void chapter.refetch()}>Retry</button>
            </div>
          ) : (
            <p className="reader-notice" role="status">
              Opening…
            </p>
          ))}
      </div>
      <div className="reader-running" aria-hidden={controls}>
        {!controls && undo}
        <span className="reader-percent">{percent}%</span>
      </div>
      {contents && (
        <Contents
          book={book}
          current={heading}
          chapter={place.chapter}
          pick={(to, anchor) => {
            setContents(false)
            setBack(undefined)
            go(to, { anchor })
            stage.current!.focus({ preventScroll: true })
          }}
        />
      )}
      {controls && (
        <div className="reader-over">
          <div className="reader-bar reader-pages">
            {side('left')}
            <input
              type="range"
              dir={rtl ? 'rtl' : 'ltr'}
              aria-label="Position in the book"
              aria-valuetext={at + '%, ' + title}
              min={0}
              max={100}
              value={at}
              onChange={(event) => setDrag(Number(event.target.value))}
              onPointerUp={commit}
              onKeyUp={commit}
              onBlur={commit}
            />
            {undo}
            <span aria-live="polite">{at}%</span>
            {side('right')}
          </div>
        </div>
      )}
    </>
  )
}

function Contents({
  book,
  current,
  chapter,
  pick,
}: {
  book: Epub
  current: number
  chapter: number
  pick: (chapter: number, anchor?: string) => void
}) {
  const list = useRef<HTMLElement>(null)
  // Books without a table of contents list their sections.
  const own = book.contents.length > 0
  const entries = own
    ? book.contents
    : book.chapters.map((_, index) => ({
        title: 'Section ' + (index + 1),
        chapter: index,
        anchor: undefined,
        depth: 0,
      }))
  useEffect(() => {
    const node =
      list.current!.querySelector<HTMLElement>('[aria-current]') ??
      list.current!.querySelector('button')
    node?.focus()
    node?.scrollIntoView({ block: 'center' })
  }, [])
  return (
    <nav
      ref={list}
      className="reader-contents"
      aria-label="Contents"
      dir={book.rtl ? 'rtl' : 'ltr'}
    >
      <ol>
        {entries.map((entry, index) => (
          <li key={index}>
            <button
              aria-current={index === (own ? current : chapter) ? 'location' : undefined}
              style={{ paddingInlineStart: 16 + entry.depth * 18 }}
              onClick={() => pick(entry.chapter, entry.anchor ?? undefined)}
            >
              {entry.title}
            </button>
          </li>
        ))}
      </ol>
    </nav>
  )
}
