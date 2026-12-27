// Preferences are optional in browsers that block storage on LAN addresses.
export function preference(key: string, value?: string) {
  try {
    if (value !== undefined) localStorage.setItem(key, value)
    return localStorage.getItem(key)
  } catch {
    return null
  }
}

export function applyDisplayMode(value: string | null) {
  const mode = value === 'dark' || value === 'light' ? value : 'system'
  document.documentElement.dataset.theme = mode
  return mode
}
