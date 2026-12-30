/** Takes the keyboard to a result that replaced the pressed button. Someone who has moved on
 *  meanwhile keeps their place. */
export function focusResult(result: HTMLElement | null) {
  const at = document.activeElement
  if (!at || at === document.body) result?.focus()
}
