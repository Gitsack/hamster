// Convert bookmarks from the server-rendered app to the single-page client.
export function legacyRoute(path: string, search: string) {
  const tools: Record<string, string> = {
    '/dashboard': 'overview',
    '/requests': 'missing',
    '/library/add': 'discover',
    '/settings': 'settings',
    '/watchlist': 'watchlist',
    '/calendar': 'calendar',
    '/activity': 'activity',
    '/activity/queue': 'activity',
    '/activity/imports': 'imports',
    '/settings/media': 'media',
    '/settings/media-management': 'media',
    '/settings/quality': 'quality',
    '/settings/discovery': 'discovery',
    '/settings/playback': 'playback',
    '/settings/system': 'system',
    '/settings/notifications': 'integrations',
    '/settings/webhooks': 'integrations',
    '/settings/users': 'users',
    '/settings/profile': 'account',
    '/settings/ui': 'account',
    '/settings/indexers': 'indexers',
    '/settings/download-clients': 'download-clients',
  }
  if (tools[path]) return 'tools/' + tools[path]
  const params = new URLSearchParams(search)
  if (path === '/activity/history') return 'tools/activity/history' + search
  const explore = path.match(/^\/(?:discover|explore)(?:\/(movies|tv)(?:\/([a-z_-]+))?)?$/)
  if (explore) {
    if (explore[2]) params.set('lane', explore[2])
    return (
      'tools/discover/' +
      (explore[1] === 'tv' ? 'tvshows' : 'movies') +
      (params.size ? '?' + params : '')
    )
  }
  if (path === '/search') {
    const music: Record<string, string> = {
      artist: 'artists',
      album: 'albums',
      song: 'tracks',
      track: 'tracks',
    }
    const selected = params.get('type') || 'artist'
    const modes: Record<string, string> = {
      movies: 'movies',
      tv: 'tvshows',
      books: 'books',
      direct: 'direct',
      music: Object.hasOwn(music, selected) ? music[selected] : 'artists',
    }
    const mode = params.get('mode') || 'movies'
    const q = params.get('q')
    return (
      'tools/discover/' +
      (Object.hasOwn(modes, mode) ? modes[mode] : 'movies') +
      (q ? '?q=' + encodeURIComponent(q) : '')
    )
  }
  if (path === '/library') {
    const tab = params.get('tab') || 'movies'
    const views: Record<string, string> = {
      tv: 'tvshows',
      movies: 'movies',
      books: 'books',
      music: params.get('view') === 'files' ? 'tools/tracks' : 'artists',
      missing: 'tools/missing',
    }
    return Object.hasOwn(views, tab) ? views[tab] : 'movies'
  }
  const match = path.match(/^\/(movie|tvshow|book|album|artist|author)\/([a-f0-9-]{36})$/i)
  if (match) return match[1].toLowerCase() + 's/' + match[2]
}
