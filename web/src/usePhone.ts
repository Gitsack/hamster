import { useSyncExternalStore } from 'react'

// The same width at which the tab bar replaces the drawer button (tab-bar.css).
const phone = matchMedia('(max-width: 639px)')

function subscribe(onChange: () => void) {
  phone.addEventListener('change', onChange)
  return () => phone.removeEventListener('change', onChange)
}

/** True while the phone layout is showing. */
export function usePhone() {
  return useSyncExternalStore(subscribe, () => phone.matches)
}
