// Positions, layout and links of EPUB books. Kept free of React and the DOM so Node can test it.
export type Heading = { title: string; chapter: number; anchor?: string | null; depth: number }
/** GET /playback/book/{id}/epub */
export type Epub = {
  language?: string | null
  rtl: boolean
  chapters: { path: string; size: number }[]
  contents: Heading[]
}

/** A character of a chapter. Text size and screen size change pages, never this. */
export type Place = { chapter: number; offset: number }
export function parsePlace(text: unknown): Place | undefined {
  const match = typeof text === 'string' && /^(\d{1,9}):(\d{1,9})$/.exec(text)
  return match ? { chapter: Number(match[1]), offset: Number(match[2]) } : undefined
}
export const placeText = (place: Place) => place.chapter + ':' + Math.min(place.offset, 999999999)

/** How far into the book a share (0 to 1) of a chapter is, in percent. */
export function percentAt(chapters: Epub['chapters'], chapter: number, share: number) {
  const total = chapters.reduce((sum, c) => sum + c.size, 0)
  const before = chapters.slice(0, chapter).reduce((sum, c) => sum + c.size, 0)
  return total ? ((before + (chapters[chapter]?.size ?? 0) * share) / total) * 100 : 0
}
export function atPercent(chapters: Epub['chapters'], percent: number) {
  const total = chapters.reduce((sum, c) => sum + c.size, 0)
  let left = (total * Math.min(100, Math.max(0, percent))) / 100
  for (const [chapter, { size }] of chapters.entries()) {
    if (left < size) return { chapter, share: left / size }
    left -= size
  }
  return { chapter: chapters.length - 1, share: 1 }
}

/** The entry of the table of contents being read. `start` finds an anchor in this chapter. */
export function headingAt(
  contents: Heading[],
  place: Place,
  start: (anchor: string) => number | undefined
) {
  let current = -1
  contents.forEach((heading, index) => {
    if (heading.chapter > place.chapter) return
    if (heading.chapter === place.chapter && heading.anchor) {
      if ((start(heading.anchor) ?? 0) > place.offset) return
    }
    if (current < 0 || heading.chapter >= contents[current].chapter) current = index
  })
  return current
}

/** The archive path a link in `from` leads to. Links that leave the book lead nowhere. */
export function resolveLink(from: string, href: string) {
  const base = 'http://epub.invalid/'
  try {
    const url = new URL(href.trim(), base + from.split('/').map(encodeURIComponent).join('/'))
    if (url.origin !== 'http://epub.invalid') return
    return {
      path: decodeURIComponent(url.pathname.slice(1)),
      anchor: decodeURIComponent(url.hash.slice(1)) || undefined,
    }
  } catch {
    return
  }
}
export const memberPath = (path: string) => path.split('/').map(encodeURIComponent).join('/')

export type TextView = {
  layout: 'pages' | 'scroll'
  size: number
  spacing: 'tight' | 'normal' | 'wide'
  margins: 'narrow' | 'normal' | 'wide'
  font: 'serif' | 'sans'
  /** Follows the display mode of Hamster until chosen here. */
  paper?: 'light' | 'sepia' | 'dark'
}
export const sizes = { least: 14, most: 34, step: 2 }
export const lineHeights = { tight: 1.4, normal: 1.6, wide: 1.9 }
const sideMargins = { narrow: 14, normal: 24, wide: 44 }
const lineLengths = { narrow: 42, normal: 36, wide: 30 }

export function savedText(saved?: string | null): TextView {
  let value: Record<string, unknown> = {}
  try {
    value = JSON.parse(saved || '{}') ?? {}
  } catch {
    /* Fall back to the defaults. */
  }
  const one = <T extends string>(key: string, choices: readonly T[]) =>
    choices.find((choice) => choice === value[key])
  const size = Number(value.size)
  return {
    layout: one('layout', ['pages', 'scroll']) ?? 'pages',
    size: size >= sizes.least && size <= sizes.most ? Math.round(size) : 18,
    spacing: one('spacing', ['tight', 'normal', 'wide']) ?? 'normal',
    margins: one('margins', ['narrow', 'normal', 'wide']) ?? 'normal',
    font: one('font', ['serif', 'sans']) ?? 'serif',
    paper: one('paper', ['light', 'sepia', 'dark']),
  }
}

/** Two pages side by side where both keep a comfortable line, and lines that never grow too long. */
export function textColumns(width: number, view: TextView) {
  const longest = lineLengths[view.margins] * view.size
  const margin = sideMargins[view.margins]
  const count = view.layout === 'pages' && width >= 2 * (26 * view.size + 2 * margin) ? 2 : 1
  const stride = width / count
  const text = Math.max(60, Math.min(longest, stride - 2 * margin))
  return { count, width: text, gap: Math.max(0, stride - text) }
}

// What a book may decide about its own look. Colours, fonts, positions and anything that takes
// a URL are left out, so a stylesheet cannot load, cover or hide the reader's own controls.
const keywords: Record<string, RegExp> = {
  'font-style': /^(normal|italic|oblique)$/,
  'font-weight': /^(normal|bold|bolder|lighter|[1-9]00)$/,
  'font-variant-caps': /^(normal|small-caps|all-small-caps)$/,
  'text-align': /^(left|right|center|justify|start|end)$/,
  'text-transform': /^(none|uppercase|lowercase|capitalize)$/,
  'text-decoration-line': /^(none|underline|line-through)$/,
  'vertical-align': /^(baseline|sub|super|top|middle|bottom)$/,
  'white-space': /^(normal|pre|pre-wrap|pre-line)$/,
  'list-style-type': /^(none|disc|circle|square|decimal|(lower|upper)-(roman|alpha|latin))$/,
  'direction': /^(ltr|rtl)$/,
  'unicode-bidi': /^(normal|embed|isolate|plaintext)$/,
  'float': /^(none|left|right)$/,
  'clear': /^(none|left|right|both)$/,
  'display': /^(none|block|inline|inline-block)$/,
  'break-before': /^(auto|avoid|page|always)$/,
  'break-inside': /^(auto|avoid)$/,
}
const lengths: Record<string, number> = {
  'font-size': 4,
  'text-indent': 4,
  'margin-top': 6,
  'margin-bottom': 6,
  'margin-left': 6,
  'margin-right': 6,
}
export const bookStyles = [...Object.keys(keywords), ...Object.keys(lengths)]
export function safeStyle(property: string, value: string) {
  if (Object.hasOwn(keywords, property)) return keywords[property].test(value)
  if (!Object.hasOwn(lengths, property)) return false
  if (value === '0' || value === '0px') return property !== 'font-size'
  // Relative sizes only, so the reader's text size always applies.
  const match = /^(\d*\.?\d+)(em|%)$/.exec(value)
  if (!match) return false
  const em = match[2] === '%' && property !== 'font-size' ? Number(match[1]) / 8 : Number(match[1])
  const size = property === 'font-size' && match[2] === '%' ? em / 100 : em
  return size <= lengths[property] && (property !== 'font-size' || size >= 0.6)
}
