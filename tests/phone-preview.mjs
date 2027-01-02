// Serves web/dist with sample data, to try the web client on a real phone.
// It never reaches a Hamster server, a database or your files, and changes are not kept.
//
//   npm --prefix web ci && npm --prefix web run build
//   node tests/phone-preview.mjs                       this computer only
//   node tests/phone-preview.mjs --host 192.168.1.20   your home network, at this computer's address
import { createServer } from 'node:http'
import { existsSync, readFileSync, statSync } from 'node:fs'
import { extname, join, normalize } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'

const { values } = parseArgs({
  options: { host: { type: 'string' }, port: { type: 'string' }, dist: { type: 'string' } },
})
const host = values.host ?? '127.0.0.1'
const port = Number(values.port ?? 4173)
const dist = values.dist ?? fileURLToPath(new URL('../web/dist', import.meta.url))
if (!existsSync(join(dist, 'index.html'))) {
  console.error('Build the web client first: npm --prefix web ci && npm --prefix web run build')
  process.exit(1)
}

const names = ['Silver River', 'Night Train', 'Harbor Lights', 'Old Mill', 'Quiet Shore', 'Basalt']
names.push('City Lights', 'Glass Harbor', 'North Pier', 'Lost Signal', 'Coastline', 'The Orchard')
const id = (n) => '00000000-0000-0000-0000-' + String(n).padStart(12, '0')
const now = new Date().toISOString()
const movies = Array.from({ length: 48 }, (_, n) => {
  const title = names[n % 12] + ['', ' II', ' III', ' IV'][Math.floor(n / 12)]
  const numbers = { year: 1980 + n, runtime: 80 + n, tmdbId: n + 1, rating: 7 }
  const state = { hasFile: n % 3 > 0, requested: true, monitored: true }
  return { id: id(n), title, name: title, posterUrl: '/cover/' + n, overview: 'Sample.', genres: ['Drama'], ...numbers, ...state }
})
const cards = movies.slice(0, 10).map((m, n) => ({
  ...{ id: m.id, title: m.title, section: 'movies', tmdbId: String(n + 1), runtime: 95, fit: true },
  ...{ art: '/cover/' + n, imported: now },
}))
const shelf = (owned, wanted, creators = 0) => ({ owned, wanted, creators })
const replies = {
  me: { id: id(900), email: 'sam@example.test', fullName: 'Sam', isAdmin: true },
  capabilities: { writable: true, jobs: false, media: ['movies', 'tv', 'music', 'books'] },
  dashboard: {
    shelves: { movies: shelf(48, 16), tvshows: shelf(704, 94), albums: shelf(1190, 0), books: shelf(17, 1) },
    ...{ recent: cards, clients: 1, indexers: 4, prowlarr: false, stuck: [] },
  },
  'system/health-summary': { level: 'ok', checks: [], rootFolders: [] },
  'activity/counts': {
    ...{ active: 0, importing: 0, failed: 0, stalled: 0, failedRoutine: 0, archived: 0 },
    ...{ stuckImporting: 0, unmatchedPending: 0, unreachable: [] },
  },
  'user/profile': { email: 'sam@example.test', fullName: 'Sam', librarySorts: {} },
  'requests/pending': { items: [] },
  'me/requests': { items: [] },
  'reports/count': { open: 2 },
  queue: [],
  tonight: cards,
  'user/next': [],
  'user/resume': cards.slice(0, 2).map((c, n) => ({
    ...{ id: id(800 + n), itemId: c.id, kind: 'movie', section: 'movies', title: c.title, art: c.art },
    ...{ subtitle: '2024', at: now, start: 600, duration: 6000, transcode: false },
  })),
  movies,
  albums: movies.slice(0, 12).map((m) => ({ ...m, artistId: id(700), artistName: 'Daybreak', trackCount: 9 })),
  artists: [{ id: id(700), name: 'Daybreak', requested: true, monitored: true, albumCount: 12 }],
  tvshows: [],
  'user/watched': { movies: [], shows: [] },
  books: [],
  authors: [],
  qualityprofiles: ['HD', 'UHD', 'Any'].map((name, n) => ({ id: 'p' + n, name, mediaType: 'movies' })),
  tags: ['Family', 'Favorites', 'Kids', 'Holiday', 'Classics', 'To rewatch'].map((name, n) => ({ id: 't' + n, name, mediaCount: 0 })),
  'tracks/files': Array.from({ length: 30 }, (_, n) => ({
    ...{ id: 'song' + n, title: 'Song ' + n, artist: 'Daybreak', album: 'Coastline', albumId: 'album' },
  })),
}

const day = (offset) => {
  const date = new Date()
  date.setDate(date.getDate() + offset)
  return [date.getFullYear(), date.getMonth() + 1, date.getDate()].map((n) => String(n).padStart(2, '0')).join('-')
}
// Around today, whenever the preview runs: on disk, missing, downloading and upcoming.
const releases = [-16, -9, -5, -2, 0, 0, 0, 3, 6, 11, 17, 24].map((offset, n) => ({
  ...{ uid: 'release' + n, id: id(n), section: 'movies', mediaType: 'movie', title: movies[n].title },
  ...{ description: 'In cinemas', art: '/cover/' + n, startDate: day(offset), requested: n !== 9 },
  ...{ hasFile: offset <= 0 && n % 3 > 0, downloading: n === 6 },
}))

// Discover: every fourth title is already in the library, the others are new.
const catalog = (show, category = '') => {
  const shift = [...category].reduce((sum, letter) => sum + letter.charCodeAt(0), 0) % 12
  return Array.from({ length: 20 }, (_, n) => {
    const at = (n + shift) % 48
    const owned = !show && n % 4 === 0
    return {
      title: owned ? movies[at].title : (show ? 'The ' : 'New ') + movies[at].title,
      ...{ tmdbId: owned ? at + 1 : (show ? 2000 : 1000) + at, year: 1980 + at, posterUrl: '/cover/' + at },
      ...{ overview: 'Sample.', rating: 7, genres: ['Drama'], saved: false, ...(owned && { libraryId: id(at) }) },
    }
  })
}
const pick = (mediaType) => (v) => ({
  ...{ ...v, key: mediaType + ':' + v.tmdbId, mediaType, externalId: String(v.tmdbId) },
  ...{ reason: 'Sample pick', inLibrary: false },
})
const fresh = (show) => catalog(show).filter((v) => !v.libraryId)
const empty = { data: [], meta: { total: 0, lastPage: 1, currentPage: 1 } }
Object.assign(replies, {
  'for-you': {
    cards: [...fresh(false).slice(0, 8).map(pick('movie')), ...fresh(true).slice(0, 4).map(pick('tv'))],
    ...{ mode: 'for-you', builtAt: now, enabledTypes: ['movie', 'tv'], preferences: { types: [] } },
  },
  'for-you/lists/skipped': { items: [] },
  watchlist: { items: fresh(false).slice(8, 11).map(pick('movie')) },
  'me/watchlist': {
    items: fresh(false).slice(8, 11).map((v) => ({
      ...{ ...pick('movie')(v), section: null, id: null, createdAt: now },
      ...{ available: false, inQueue: false, votes: null },
    })),
  },
  'tags/media': [],
  rootfolders: ['movies', 'tv', 'music', 'books'].map((mediaType) => ({
    ...{ id: 'root-' + mediaType, name: 'Sample ' + mediaType, path: '/sample/' + mediaType, mediaType },
  })),
  'settings/overview': {
    ...{ enabledMediaTypes: ['movies', 'tv', 'music', 'books'], hasTmdbApiKey: true },
    counts: {
      ...{ folders: 4, profiles: 3, formats: 0, lists: 0, indexers: 4, prowlarr: 0, clients: 1, users: 1 },
      ...{ admins: 1, targets: 0, failedHooks: 0, failedNotifications: 0 },
    },
  },
  'settings/watch-providers': { providers: [] },
  'user/watch-providers': { ids: [], region: 'US' },
  'watch-providers/links': { links: [], configured: true },
  versionprofiles: { profiles: [] },
  history: empty,
  'history/summary': { summary: {} },
  'queue/history': empty,
  'tracks/search': [],
})

/** Replies that depend on the address. Returns undefined when there is no sample. */
function reply(name, query) {
  if (name === 'calendar') {
    const [start, end] = [query.get('start') ?? '', query.get('end') ?? '9999']
    return releases.filter((r) => r.startDate >= start && r.startDate <= end)
  }
  if (name === 'me/library/status') {
    const wanted = query.get('section') === 'movies' ? (query.get('ids') ?? '').split(',') : []
    const found = movies.filter((m) => wanted.includes(String(m.tmdbId)))
    const entry = (m) => ({
      ...{ status: m.hasFile ? 'available' : 'missing', libraryId: m.id, downloadId: null },
      ...{ files: Number(m.hasFile), total: 1 },
    })
    const defaults = { rootFolderId: 'root-movies', qualityProfileId: 'p0' }
    return { items: Object.fromEntries(found.map((m) => [m.tmdbId, entry(m)])), defaults }
  }
  if (name === 'discovery/search') {
    const kind = query.get('kind')
    if (kind !== 'movies' && kind !== 'tvshows') return []
    const q = (query.get('q') ?? '').toLowerCase()
    const hits = catalog(kind === 'tvshows').filter((v) => v.title.toLowerCase().includes(q))
    return hits.map((v) => ({ ...v, image: v.posterUrl, providerId: String(v.tmdbId) }))
  }
  const discover = /^(movies|tvshows)\/discover$/.exec(name)
  if (discover) {
    const results = catalog(discover[1] === 'tvshows', query.get('category') ?? '')
    return { results, page: 1, totalPages: 1 }
  }
  const lanes = /^recommendations\/(movies|tv)$/.exec(name)
  if (lanes) {
    const source = query.get('source') ?? 'simkl'
    const label = source === 'justwatch' ? 'Popular on streaming' : 'Trending with viewers'
    return { lanes: [{ key: source + '-trending', label, items: catalog(lanes[1] === 'tv', source) }] }
  }
  const similar = /^(movies|tvshows)\/(?:[\w-]+\/)?similar$/.exec(name)
  if (similar) {
    const results = catalog(similar[1] === 'tvshows', 'similar').slice(0, 10)
    return { tmdbId: 1, results: results.map((v) => ({ ...v, tmdbId: String(v.tmdbId), inLibrary: !!v.libraryId })) }
  }
  if (/^for-you\/extras\/(movie|tv)\/\d+$/.test(name)) {
    const cast = ['Ana Sample', 'Ben Sample', 'Cleo Sample'].map((who, n) => ({ id: n + 1, name: who, character: 'Role ' + (n + 1) }))
    return { key: null, cast, directors: [{ id: 9, name: 'Dana Sample' }], genres: ['Drama'], overview: 'Sample.', rating: 7, runtime: 95 }
  }
  const explore = /^explore\/(?:person|collection)\/(movie|tv)\/\d+$/.exec(name)
  if (explore) return { name: 'Sample collection', art: null, description: 'Sample.', results: catalog(explore[1] === 'tv', 'explore') }
  if (name.startsWith('files/links/movies/')) return []
  const [, key, part] = /^movies\/([\w-]+)(?:\/(versions|settings))?$/.exec(name) ?? []
  const movie = movies.find((m) => m.id === key)
  if (movie && !part) {
    return { ...movie, backdropUrl: null, status: 'released', releaseDate: movie.year + '-06-01', movieFile: null }
  }
  if (movie && part === 'versions') return { profiles: [], versions: [] }
  if (movie && part === 'settings') {
    return {
      ...{ qualityProfileId: 'p0', rootFolderId: 'root-movies', rootFolderPath: '/sample/movies' },
      ...{ monitored: true, mediaType: 'movies', files: 0, bytes: 0 },
    }
  }
  return Object.hasOwn(replies, name) ? replies[name] : undefined
}

/** Three quiet minutes of a 220 Hz tone, as 8-bit mono WAV. */
function tone() {
  const rate = 8000
  const samples = rate * 180
  const wav = Buffer.alloc(44 + samples)
  wav.write('RIFF', 0)
  wav.writeUInt32LE(36 + samples, 4)
  wav.write('WAVEfmt ', 8)
  wav.writeUInt32LE(16, 16)
  for (const [at, value] of [[20, 1], [22, 1], [32, 1], [34, 8]]) wav.writeUInt16LE(value, at)
  wav.writeUInt32LE(rate, 24)
  wav.writeUInt32LE(rate, 28)
  wav.write('data', 36)
  wav.writeUInt32LE(samples, 40)
  for (let n = 0; n < samples; n++) wav[44 + n] = 128 + 6 * Math.sin((n * 2 * Math.PI * 220) / rate)
  return wav
}
const audio = tone()
function cover(n) {
  const hue = (n * 47) % 360
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 450" width="300" height="450"><rect width="300" height="450" fill="hsl(${hue} 45% 38%)"/><circle cx="210" cy="140" r="90" fill="hsl(${hue + 40} 60% 60%)"/><rect y="290" width="300" height="160" fill="hsl(${hue} 50% 22%)"/></svg>`
}
const types = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css' }
Object.assign(types, { '.svg': 'image/svg+xml', '.woff2': 'font/woff2', '.json': 'application/json' })

// The browser itself refuses to load anything from another address.
const policy = "default-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; style-src 'self' 'unsafe-inline'; frame-src 'none'"

/** The address as a URL, or undefined. `//` is a valid request path but not a valid relative URL. */
function parse(address) {
  try {
    return new URL(address.startsWith('/') ? 'http://preview' + address : address)
  } catch {
    return undefined
  }
}

function handle(request, response) {
  const send = (status, type, body, headers = {}) => {
    const fixed = { 'Content-Length': Buffer.byteLength(body), 'Content-Security-Policy': policy }
    response.writeHead(status, { 'Content-Type': type, ...fixed, ...headers })
    response.end(request.method === 'HEAD' ? undefined : body)
  }
  const json = (status, value) => send(status, 'application/json', JSON.stringify(value))
  const url = parse(request.url)
  if (!url) return json(400, { message: 'This address is not valid.' })
  const path = url.pathname
  if (path.startsWith('/api/v1/')) {
    const name = path.slice(8)
    if (!['GET', 'HEAD'].includes(request.method)) {
      request.resume()
      return json(200, { processed: 1, assigned: 1, removed: 1, count: 1, found: false, id: id(0), providers: {}, updated: [], warnings: [], message: 'Sample data' })
    }
    if (name.startsWith('playback/stream/') && !name.endsWith('/info')) {
      const range = /^bytes=(\d+)-(\d*)$/.exec(request.headers.range ?? '')
      const headers = { 'Accept-Ranges': 'bytes' }
      if (!range) return send(200, 'audio/wav', audio, headers)
      const from = Number(range[1])
      const to = Math.min(range[2] ? Number(range[2]) : Infinity, audio.length - 1)
      if (from > to) return send(416, 'text/plain', '')
      headers['Content-Range'] = `bytes ${from}-${to}/${audio.length}`
      return send(206, 'audio/wav', audio.subarray(from, to + 1), headers)
    }
    if (name === 'calendar.ics') return send(200, 'text/calendar', 'BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n')
    const value = reply(name, url.searchParams)
    return value ? json(200, value) : json(404, { message: 'Not in the sample data' })
  }
  if (path.startsWith('/cover/')) return send(200, 'image/svg+xml', cover(parseInt(path.slice(7)) || 0))
  let file = join(dist, normalize(path))
  if (!file.startsWith(dist) || !existsSync(file) || !statSync(file).isFile()) file = join(dist, 'index.html')
  send(200, types[extname(file)] ?? 'application/octet-stream', readFileSync(file))
}

const server = createServer((request, response) => {
  // One bad request must not end the preview for everyone else.
  try {
    handle(request, response)
  } catch (error) {
    console.error('Could not answer a request:', error.message)
    if (response.headersSent) return response.destroy()
    response.writeHead(500, { 'Content-Type': 'application/json' })
    response.end('{"message":"The preview could not answer this request."}')
  }
})
server.listen(port, host, () =>
  console.log(`Sample Hamster on http://${host}:${server.address().port}/  Stop it with Ctrl+C.`)
)
