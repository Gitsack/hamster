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
  calendar: cards.slice(0, 4).map((c) => ({ ...c, uid: c.id, startDate: now.slice(0, 10), hasFile: false })),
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

const server = createServer((request, response) => {
  const send = (status, type, body, headers = {}) => {
    response.writeHead(status, { 'Content-Type': type, 'Content-Length': Buffer.byteLength(body), ...headers })
    response.end(request.method === 'HEAD' ? undefined : body)
  }
  const json = (status, value) => send(status, 'application/json', JSON.stringify(value))
  const path = new URL(request.url, 'http://preview').pathname
  if (path.startsWith('/api/v1/')) {
    const name = path.slice(8)
    if (!['GET', 'HEAD'].includes(request.method)) {
      request.resume()
      return json(200, { processed: 1, assigned: 1, removed: 1, count: 1, found: false, message: 'Sample data' })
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
    return Object.hasOwn(replies, name) ? json(200, replies[name]) : json(404, { message: 'Not in the sample data' })
  }
  if (path.startsWith('/cover/')) return send(200, 'image/svg+xml', cover(parseInt(path.slice(7)) || 0))
  let file = join(dist, normalize(path))
  if (!file.startsWith(dist) || !existsSync(file) || !statSync(file).isFile()) file = join(dist, 'index.html')
  send(200, types[extname(file)] ?? 'application/octet-stream', readFileSync(file))
})
server.listen(port, host, () =>
  console.log(`Sample Hamster on http://${host}:${server.address().port}/  Stop it with Ctrl+C.`)
)
