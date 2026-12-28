const acronyms: Record<string, string> = { ep: 'EP' }
/** Turn a stored value such as album or download_failed into words. */
export function enumLabel(value?: string | null) {
  if (!value) return ''
  const text = value.replaceAll('_', ' ')
  return acronyms[text.toLowerCase()] ?? text[0].toUpperCase() + text.slice(1)
}

export const clientNames: Record<string, string> = {
  sabnzbd: 'SABnzbd',
  nzbget: 'NZBGet',
  qbittorrent: 'qBittorrent',
  transmission: 'Transmission',
  deluge: 'Deluge',
  rtorrent: 'rTorrent',
}
