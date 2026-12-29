// How the reader lays out and turns pages. Kept free of React so Node can test it.
export type View = { layout: 'pages' | 'strip'; rtl: boolean; fit: 'page' | 'width' }
export type Turn = 'next' | 'previous' | 'first' | 'last'

/** Formats the server splits into pages (crates/playback/src/pages.rs), and EPUB (epub.rs). */
export function readable(path?: string | null) {
  return /\.(cbz|cbr|cb7|pdf)$/i.test(path ?? '') || isEpub(path)
}
export function isEpub(path?: string | null) {
  return /\.epub$/i.test(path ?? '')
}

/** The saved choice for a series. Manga reads right to left until told otherwise. */
export function savedView(kind?: string, saved?: string | null): View {
  let value: Partial<View> | null = null
  try {
    value = JSON.parse(saved || 'null')
  } catch {
    /* Fall back to the defaults. */
  }
  return {
    layout: value?.layout === 'strip' ? 'strip' : 'pages',
    rtl: typeof value?.rtl === 'boolean' ? value.rtl : kind === 'manga',
    fit: value?.fit === 'width' ? 'width' : 'page',
  }
}

/** Arrows and tap zones follow the screen, so the left side is "next" in right-to-left books. */
export function sideTurn(side: 'left' | 'right', rtl: boolean): Turn {
  return (side === 'left') === rtl ? 'next' : 'previous'
}
export function keyTurn(key: string, rtl: boolean): Turn | undefined {
  if (key === 'ArrowLeft') return sideTurn('left', rtl)
  if (key === 'ArrowRight') return sideTurn('right', rtl)
  if (key === 'Home') return 'first'
  if (key === 'End') return 'last'
}
/** Outer thirds turn the page. The middle shows or hides the controls. */
export function tapTurn(x: number, width: number, rtl: boolean): Turn | undefined {
  if (x < width / 3) return sideTurn('left', rtl)
  if (x > (width * 2) / 3) return sideTurn('right', rtl)
}
export function turned(page: number, turn: Turn, total: number) {
  const to = { next: page + 1, previous: page - 1, first: 1, last: total }[turn]
  return Math.min(total, Math.max(1, to))
}

/** A quick, mostly sideways swipe moves the page along with the finger. */
export function swipeTurn(dx: number, dy: number, ms: number, rtl: boolean): Turn | undefined {
  if (ms > 700 || Math.abs(dx) < 45 || Math.abs(dx) < Math.abs(dy) * 1.5) return
  return sideTurn(dx < 0 ? 'right' : 'left', rtl)
}
