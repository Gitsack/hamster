// Browsers close a popover on an outside tap and still press what is under the finger.
// Beside these menus that could change every selected title, so the tap only closes them.
const MENUS = '.item-tools:popover-open, .file-actions:popover-open'

/** The menu that the current outside touch is about to close. */
let closing: HTMLElement | null = null
const forget = () => {
  closing = null
}

addEventListener(
  'pointerdown',
  (e) => {
    if (!e.isPrimary) return
    closing = null
    // A mouse keeps the browser's behavior.
    if (e.pointerType === 'mouse') return
    const menu = document.querySelector<HTMLElement>(MENUS)
    const target = e.target as Element
    // The menu's own button already closes it.
    if (!menu || menu.contains(target) || target.closest(`[popovertarget="${menu.id}"]`)) return
    closing = menu
  },
  true
)
// The touch became a scroll, or a key is pressed next: neither is this tap.
addEventListener('pointercancel', forget, true)
addEventListener('keydown', forget, true)
addEventListener(
  'touchend',
  (e) => {
    if (!closing) return
    // No click, focus or picker follows. Scrolling never gets here.
    e.preventDefault()
    if (closing.matches(':popover-open')) closing.hidePopover()
    closing = null
  },
  { capture: true, passive: false }
)
// A pen may send a click without touch events.
addEventListener(
  'click',
  (e) => {
    if (!closing) return
    closing = null
    e.preventDefault()
    e.stopImmediatePropagation()
  },
  true
)
