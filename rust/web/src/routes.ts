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
  }
  if (tools[path]) return 'tools/' + tools[path]
  if (path === '/library') {
    const params = new URLSearchParams(search)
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
