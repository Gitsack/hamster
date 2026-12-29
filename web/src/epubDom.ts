// Turns the untrusted markup of an EPUB into safe elements and lays them out in pages.
import { bookStyles, resolveLink, safeStyle, textColumns, type TextView } from './epub'

const HTML = 'http://www.w3.org/1999/xhtml'
const MATH = 'http://www.w3.org/1998/Math/MathML'
const list = (text: string) => new Set(text.split(' '))
const kept = list(
  'section article aside header footer nav div p h1 h2 h3 h4 h5 h6 blockquote q cite pre code ' +
    'kbd samp var em strong i b u s small sub sup mark abbr dfn time span br hr wbr ul ol li ' +
    'dl dt dd table caption thead tbody tfoot tr th td figure figcaption ruby rt rp del ins ' +
    'bdi bdo address'
)
const math = list(
  'math mrow mi mn mo ms mtext mspace mfrac msqrt mroot msub msup msubsup munder mover ' +
    'munderover mmultiscripts mprescripts mtable mtr mtd mstyle mpadded mphantom merror'
)
/** Gone with everything inside. Other unknown elements only lose their tag. */
const dropped = list(
  'script style template title head iframe frame frameset object embed applet param noscript ' +
    'noembed noframes xmp plaintext input select textarea button datalist option meter progress ' +
    'base link meta audio video source track canvas dialog portal slot annotation annotation-xml'
)
const DEPTH = 200

export type Link = { path: string; anchor?: string }
export type Chapter = {
  body: DocumentFragment
  /** Where each link leads. The elements themselves carry no address from the book. */
  links: WeakMap<Element, Link>
}

/** Parses without running, loading or displaying anything. */
export function parseChapter(text: string) {
  const parser = new DOMParser()
  // A document type may declare entities. None are needed.
  const xml = text.replace(/<!DOCTYPE[^[>]*(\[[\s\S]*?\]\s*)?>/i, '')
  const strict = parser.parseFromString(xml, 'application/xhtml+xml')
  const failed = strict.getElementsByTagName('parsererror').length
  if (!failed && strict.documentElement.localName === 'html') return strict
  // HTML would read <title/> or <a id="x"/> as an opening tag.
  const open = xml.replace(
    /<(title|script|style|a|p|div|span|i|b|em|strong|td|th|li)(\s[^<>]*)?\/>/gi,
    '<$1$2></$1>'
  )
  return parser.parseFromString(open, 'text/html')
}

/** Stylesheets of a parsed chapter: linked ones by their archive path, others as text. */
export function chapterStyles(source: Document, path: string) {
  return [...source.querySelectorAll('link, style')].flatMap((node) => {
    if (node.localName === 'style') return { text: node.textContent ?? '' }
    const rel = (node.getAttribute('rel') ?? '').toLowerCase().split(/\s+/)
    if (!rel.includes('stylesheet') || rel.includes('alternate')) return []
    const link = resolveLink(path, node.getAttribute('href') ?? '')
    return link ? { path: link.path } : []
  })
}

function safeRules(style: CSSStyleDeclaration) {
  return bookStyles.flatMap((property) => {
    const value = style.getPropertyValue(property).trim().toLowerCase()
    return value && safeStyle(property, value) ? property + ':' + value : []
  })
}

/** The part of a book's stylesheet that is safe and leaves the reader's own choices alone. */
export function safeSheet(css: string) {
  const result = new CSSStyleSheet()
  try {
    // A constructed sheet ignores @import and fetches nothing while it is not in use.
    const source = new CSSStyleSheet()
    source.replaceSync(css)
    for (const rule of source.cssRules) {
      if (!(rule instanceof CSSStyleRule) || /:host|::slotted|::part/i.test(rule.selectorText))
        continue
      const rules = safeRules(rule.style)
      if (rules.length) result.insertRule(rule.selectorText + '{' + rules.join(';') + '}')
    }
  } catch {
    /* A stylesheet the browser cannot read is only decoration. */
  }
  return result
}

/**
 * Builds new elements from an allowlist instead of cleaning the old ones. No attribute that
 * could hold script or an address is copied. Pictures point at this server, by archive path.
 */
export function cleanChapter(source: Document, path: string, image: (path: string) => string) {
  const links: Chapter['links'] = new WeakMap()
  function picture(from: string | null, alt: string) {
    const target = from && !/^data:/i.test(from.trim()) ? resolveLink(path, from) : undefined
    if (!target?.path) return
    const img = document.createElement('img')
    img.src = image(target.path)
    img.alt = alt
    img.draggable = false
    return img
  }
  function drawing(svg: Element) {
    const label =
      svg.getAttribute('aria-label') ??
      [...svg.children].find((node) => node.localName === 'title')?.textContent ??
      ''
    const inside = [...svg.getElementsByTagNameNS('*', 'image')]
    if (inside.length)
      return inside.flatMap(
        (node) =>
          picture(
            node.getAttribute('href') ??
              node.getAttributeNS('http://www.w3.org/1999/xlink', 'href') ??
              node.getAttribute('xlink:href'),
            label
          ) ?? []
      )
    // As a picture, a drawing can neither run scripts nor load anything.
    const img = document.createElement('img')
    img.src = 'data:image/svg+xml,' + encodeURIComponent(new XMLSerializer().serializeToString(svg))
    img.alt = label
    img.draggable = false
    return [img]
  }
  function describe(node: Element, copy: Element) {
    const id = node.getAttribute('id') || (node.localName === 'a' && node.getAttribute('name'))
    if (id) copy.id = id
    const names = node.getAttribute('class')
    if (names) copy.setAttribute('class', names)
    const lang = node.getAttribute('lang') ?? node.getAttribute('xml:lang')
    if (lang && /^[a-z0-9-]{1,35}$/i.test(lang)) copy.setAttribute('lang', lang)
    const dir = node.getAttribute('dir')?.toLowerCase()
    if (dir && ['ltr', 'rtl', 'auto'].includes(dir)) copy.setAttribute('dir', dir)
    const title = node.getAttribute('title')
    if (title) copy.setAttribute('title', title)
    for (const name of ['colspan', 'rowspan', 'start', 'value']) {
      const number = node.getAttribute(name)
      if (number && /^\d{1,4}$/.test(number)) copy.setAttribute(name, number)
    }
    const style = (node as HTMLElement).style as CSSStyleDeclaration | undefined
    if (style?.length && copy instanceof HTMLElement)
      for (const rule of safeRules(style)) {
        const [property, value] = rule.split(':')
        copy.style.setProperty(property, value)
      }
  }
  function copy(node: Node, into: Node, depth: number) {
    if (node.nodeType === Node.TEXT_NODE || node.nodeType === Node.CDATA_SECTION_NODE) {
      into.appendChild(document.createTextNode(node.nodeValue ?? ''))
      return
    }
    if (!(node instanceof Element)) return
    const name = node.localName.toLowerCase()
    if (dropped.has(name)) return
    if (name === 'svg') return void drawing(node).forEach((img) => into.appendChild(img))
    if (name === 'img' || name === 'image') {
      const img = picture(node.getAttribute('src'), node.getAttribute('alt') ?? '')
      if (img) {
        describe(node, img)
        into.appendChild(img)
      }
      return
    }
    let next = into
    if (name === 'a') {
      const link = node.hasAttribute('href') && resolveLink(path, node.getAttribute('href')!)
      const element = document.createElement(link ? 'a' : 'span')
      if (link) {
        links.set(element, link)
        element.setAttribute('href', location.hash)
      }
      next = element
    } else if (node.namespaceURI === MATH) {
      if (math.has(name)) next = document.createElementNS(MATH, name)
    } else if (name === 'details' || name === 'summary') {
      // Always open, because pages are counted once.
      next = document.createElement('div')
    } else if (kept.has(name)) next = document.createElementNS(HTML, name)
    // A target of a link keeps its place, whatever element it was.
    else if (node.id) next = document.createElement('span')
    if (next !== into) {
      describe(node, next as Element)
      into.appendChild(next)
    }
    if (depth > DEPTH) next.appendChild(document.createTextNode(node.textContent ?? ''))
    else for (const child of node.childNodes) copy(child, next, depth + 1)
  }
  const body = document.createDocumentFragment()
  // Books style their body, so it stays an element around the chapter.
  const main = document.createElement('div')
  const root = source.documentElement
  const from = source.querySelector('body') ?? root
  describe(from, main)
  for (const name of ['lang', 'dir']) {
    const value = root.getAttribute(name) ?? (name === 'lang' && root.getAttribute('xml:lang'))
    if (value && !main.hasAttribute(name) && /^[a-z0-9-]{1,35}$/i.test(value))
      main.setAttribute(name, value)
  }
  for (const child of from.childNodes) copy(child, main, 0)
  body.appendChild(main)
  return { body, links } satisfies Chapter
}

const readerSheet = `
:host { overflow-wrap: break-word; }
* { box-sizing: border-box; max-width: 100%; }
h1, h2, h3, h4, h5, h6 { line-height: 1.25; margin: 1.2em 0 .6em; break-after: avoid; text-wrap: balance; }
h1 { font-size: 1.6em } h2 { font-size: 1.35em } h3 { font-size: 1.15em } h4, h5, h6 { font-size: 1em }
p { margin: 0 0 .8em; orphans: 2; widows: 2; }
p, li, dd { hyphens: auto; }
img { max-height: var(--page-height); object-fit: contain; vertical-align: middle; break-inside: avoid; }
figure { margin: 1em 0; break-inside: avoid; }
figcaption, small { font-size: .85em; }
blockquote { margin: 1em 1.5em; }
pre { white-space: pre-wrap; font-size: .85em; }
table { display: block; overflow-x: auto; border-collapse: collapse; font-size: .9em; }
td, th { padding: .25em .6em; border: 1px solid var(--line); text-align: start; vertical-align: top; }
hr { border: 0; border-top: 1px solid var(--line); margin: 1.5em 20%; }
sup, sub { line-height: 0; }
a { color: var(--accent); text-underline-offset: .15em; }
a:focus-visible { outline: 3px solid color-mix(in srgb, var(--accent) 50%, transparent); outline-offset: 1px; }
`

type Piece = { node: Text | HTMLImageElement; start: number; length: number }

/** One chapter in its shadow root. Counts characters, and each picture as one. */
export class Flow {
  readonly root: ShadowRoot
  pages = 1
  length = 0
  private pieces: Piece[] = []
  private view!: TextView
  private expected = 0
  constructor(
    private stage: HTMLElement,
    private host: HTMLElement,
    private end: HTMLElement
  ) {
    this.root = host.shadowRoot ?? host.attachShadow({ mode: 'open' })
  }
  private get rtl() {
    return this.stage.dir === 'rtl'
  }
  private get paged() {
    return this.view.layout === 'pages'
  }

  show(body: DocumentFragment, sheets: CSSStyleSheet[]) {
    const base = new CSSStyleSheet()
    base.replaceSync(readerSheet)
    this.root.adoptedStyleSheets = [base, ...sheets]
    this.root.replaceChildren(body)
    this.pieces = []
    this.length = 0
    const walker = document.createTreeWalker(
      this.root,
      NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT
    )
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const image = node instanceof HTMLImageElement
      if (!image && !(node instanceof Text && node.data.trim())) continue
      const length = image ? 1 : (node as Text).length
      this.pieces.push({ node: node as Piece['node'], start: this.length, length })
      this.length += length
    }
  }

  layout(view: TextView) {
    this.view = view
    const { stage, host } = this
    const width = stage.clientWidth
    const columns = textColumns(width, view)
    const { style } = host
    style.setProperty('--page-height', stage.clientHeight + 'px')
    if (this.paged) {
      const all = columns.count * columns.width + (columns.count - 1) * columns.gap
      style.width = all + 'px'
      style.columnWidth = columns.width + 'px'
      style.columnGap = columns.gap + 'px'
      style.marginInline = columns.gap / 2 + 'px'
      const stride = columns.width + columns.gap
      const count = Math.round((host.scrollWidth + columns.gap) / stride)
      this.pages = Math.max(1, Math.ceil(count / columns.count))
    } else {
      style.width = columns.width + 'px'
      style.columnWidth = style.columnGap = ''
      style.marginInline = 'auto'
      this.pages = 1
    }
    // The last page also reaches its full width, or it could not be scrolled to.
    this.end.style.insetInlineStart = this.paged ? this.pages * width - 1 + 'px' : '0'
  }

  /** The box of a character, or of the next one that is visible. */
  private box(offset: number) {
    let low = 0
    let high = this.pieces.length - 1
    while (low < high) {
      const middle = (low + high + 1) >> 1
      if (this.pieces[middle].start <= offset) low = middle
      else high = middle - 1
    }
    const range = document.createRange()
    for (let index = low, tries = 0; index < this.pieces.length && tries < 3000; index++) {
      const { node, start, length } = this.pieces[index]
      if (node instanceof HTMLImageElement) {
        tries++
        const box = node.getBoundingClientRect()
        if (box.width || box.height) return box
        continue
      }
      for (let at = Math.max(0, offset - start); at < length && tries < 3000; at++, tries++) {
        range.setStart(node, at)
        range.setEnd(node, at + 1)
        const box = range.getClientRects()[0]
        if (box && (box.width || box.height)) return box
      }
    }
  }
  private pageOf(box: DOMRect) {
    const stage = this.stage.getBoundingClientRect()
    const x = this.rtl
      ? stage.right - box.right - this.stage.scrollLeft
      : box.left - stage.left + this.stage.scrollLeft
    const page = Math.floor((x + 1) / this.stage.clientWidth)
    return Math.min(this.pages - 1, Math.max(0, page))
  }
  get page() {
    const page = Math.round(Math.abs(this.stage.scrollLeft) / this.stage.clientWidth)
    return Math.min(this.pages - 1, page)
  }
  set page(page: number) {
    this.stage.scrollLeft = (this.rtl ? -1 : 1) * page * this.stage.clientWidth
    this.stage.scrollTop = 0
    this.expected = this.stage.scrollLeft
  }

  seek(offset: number) {
    const box = offset > 0 ? this.box(Math.min(offset, this.length - 1)) : undefined
    if (this.paged) this.page = box ? this.pageOf(box) : 0
    else {
      const top = this.stage.getBoundingClientRect().top
      this.stage.scrollLeft = 0
      this.stage.scrollTop = box ? this.stage.scrollTop + box.top - top : 0
      this.expected = this.stage.scrollTop
    }
  }
  toEnd() {
    if (this.paged) this.page = this.pages - 1
    else {
      this.stage.scrollTop = this.stage.scrollHeight
      this.expected = this.stage.scrollTop
    }
  }

  /** Tab reaches the links of this page and then the controls, not a link pages away. */
  links() {
    const page = this.page
    for (const link of this.root.querySelectorAll('a')) {
      const box = link.getClientRects()[0]
      const here = !this.paged || (box && this.pageOf(box) === page)
      link.tabIndex = here ? 0 : -1
    }
  }

  /** The first character on the screen. */
  offset() {
    if (this.atStart) return 0
    const { top } = this.stage.getBoundingClientRect()
    const page = this.page
    let low = 0
    let high = Math.max(0, this.length - 1)
    while (low < high) {
      const middle = (low + high) >> 1
      const box = this.box(middle)
      if (!box || (this.paged ? this.pageOf(box) >= page : box.bottom > top + 2)) high = middle
      else low = middle + 1
    }
    return low
  }
  /** Where an element with this id starts. */
  anchor(id: string) {
    const target = this.root.getElementById(id)
    if (!target) return
    const piece = this.pieces.find(
      ({ node }) =>
        target.contains(node) ||
        target.compareDocumentPosition(node) & Node.DOCUMENT_POSITION_FOLLOWING
    )
    return piece?.start ?? this.length
  }

  get atStart() {
    return this.paged ? this.page === 0 : this.stage.scrollTop <= 1
  }
  get atEnd() {
    const { scrollTop, clientHeight, scrollHeight } = this.stage
    return this.paged ? this.page >= this.pages - 1 : scrollTop + clientHeight >= scrollHeight - 2
  }
  /** One page on or back. False at the end of the chapter. */
  step(back: boolean) {
    if (back ? this.atStart : this.atEnd) return false
    if (this.paged) this.page += back ? -1 : 1
    else {
      this.stage.scrollTop += (back ? -0.9 : 0.9) * this.stage.clientHeight
      this.expected = this.stage.scrollTop
    }
    return true
  }
  /** Follows a scroll the reader did not start, such as focus moving to a link further on. */
  scrolled() {
    const now = this.paged ? this.stage.scrollLeft : this.stage.scrollTop
    if (Math.abs(now - this.expected) < 2) return false
    if (this.paged) {
      const at = Math.abs(now) / this.stage.clientWidth
      const before = Math.abs(this.expected) / this.stage.clientWidth
      this.page = Math.min(this.pages - 1, at > before ? Math.ceil(at - 0.01) : Math.floor(at))
    } else this.expected = now
    return true
  }
}
