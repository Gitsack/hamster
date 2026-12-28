import { useEffect, useRef, type RefObject } from 'react'

export type PlayerKeys = Partial<
  Record<' ' | 'j' | 'l' | 'f' | 'm' | 'n' | 'p' | 'ArrowLeft' | 'ArrowRight', () => void>
>

/** Browsers without :open show a native menu that keeps the keyboard to itself. */
export function pickerOpen(select: Element) {
  try {
    return select.matches(':open')
  } catch {
    return false
  }
}

/** Whether the player may take this key from whatever has the focus. */
function available(key: string, target: Element, inside: boolean, expanded: boolean) {
  const arrow = key.startsWith('Arrow')
  if (
    target.closest(
      'textarea,[contenteditable],input:not([type=range],[type=checkbox],[type=radio])'
    )
  )
    return false
  // Other screens use the arrows, and a modal owns the keyboard.
  if (!inside && !expanded && (arrow || document.querySelector('dialog[open]'))) return false
  const select = target.closest('select')
  if (select) return inside && !pickerOpen(select) && !arrow && key !== ' '
  if (arrow) return !target.closest('.volume')
  // Space presses a control reached with the keyboard. After a mouse click it pauses.
  if (key === ' ')
    return !target.closest('a,button,summary,[role=button],input')?.matches(':focus-visible')
  return true
}

/** Shortcuts work across the app while the player is open. */
export function usePlayerKeys(
  container: RefObject<HTMLElement | null>,
  expanded: boolean,
  keys: PlayerKeys
) {
  const latest = useRef({ expanded, keys })
  latest.current = { expanded, keys }
  useEffect(() => {
    function press(event: KeyboardEvent) {
      if (event.defaultPrevented || event.isComposing) return
      if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return
      const key = (event.key.length === 1 ? event.key.toLowerCase() : event.key) as keyof PlayerKeys
      const { expanded, keys } = latest.current
      const run = Object.hasOwn(keys, key) ? keys[key] : undefined
      if (!run || !(event.target instanceof Element)) return
      const inside = !!container.current?.contains(event.target)
      if (!available(key, event.target, inside, expanded)) return
      event.preventDefault()
      // Holding a key keeps seeking but must not flicker a switch.
      if (!event.repeat || !' fm'.includes(key)) run()
    }
    window.addEventListener('keydown', press)
    return () => window.removeEventListener('keydown', press)
  }, [container])
}
