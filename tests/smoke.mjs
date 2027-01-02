import assert from 'node:assert/strict'
import { execFileSync, spawn } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { passwordHash } from './password.mjs'
import { freePort } from './ports.mjs'
import pg from 'pg'

const url = new URL(process.env.DATABASE_URL)
assert.ok(['127.0.0.1', 'localhost'].includes(url.hostname))
assert.equal(url.search, '', 'Do not override connection settings via URL parameters')
assert.equal(url.pathname, '/hamster_smoke', 'Use a dedicated local hamster_smoke database')
const db = new pg.Client({ connectionString: url.href })
const bind = '127.0.0.1:43337'
const binary = fileURLToPath(new URL('../target/debug/hamster-server', import.meta.url))
const id = randomUUID()
const showId = randomUUID()
const seasonId = randomUUID()
const authorId = randomUUID()
const bookId = randomUUID()
const artistId = randomUUID()
const albumId = randomUUID()
const email = id + '@example.test'
const reader = 'reader-' + email
const password = randomUUID()
const filename = 'Silver.River.2022.1080p.mkv'
const folder = await mkdtemp(join(tmpdir(), 'hamster-test-'))

async function request(path, status, token, body) {
  const response = await fetch('http://' + bind + '/api/v1' + path, {
    method: body === undefined ? 'GET' : 'POST',
    headers: {
      ...(token ? { Authorization: 'Bearer ' + token } : {}),
      'Content-Type': 'application/json',
    },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(15000),
  })
  assert.equal(response.status, status, path + ' returned ' + response.status)
  assert.equal(response.headers.get('cache-control'), 'no-store')
  return response.status === 200 ? response.json() : undefined
}

async function seed() {
  const hash = passwordHash(password)
  // Exercise an actual codec change, including audio, with no external media.
  // HEVC and AC-3 in Matroska: the browser test needs a file Chromium cannot decode.
  execFileSync(
    'ffmpeg',
    [
      '-loglevel',
      'error',
      '-f',
      'lavfi',
      '-i',
      'testsrc2=s=160x90:r=10',
      '-f',
      'lavfi',
      '-i',
      'sine=frequency=440',
      '-t',
      '6',
      '-c:v',
      'libx265',
      '-x265-params',
      'log-level=error:pools=1:frame-threads=1',
      '-c:a',
      'ac3',
      join(folder, filename),
    ],
    { timeout: 15000 }
  )
  await writeFile(join(folder, 'notes.txt'), 'ignore')
  await writeFile(
    join(folder, filename.replace('.mkv', '.en.srt')),
    '1\n00:00:01,000 --> 00:00:04,000\nOpen the <font color="red">gate</font>\n'
  )
  await db.query(
    `INSERT INTO users (email, password, is_admin, created_at)
     VALUES ($1, $3, true, now()), ($2, $3, false, now())`,
    [email, reader, hash]
  )
  await db.query(
    `INSERT INTO root_folders (id, name, path, media_type, created_at)
     VALUES ($1, 'Smoke test', $2, 'movies', now())`,
    [id, folder]
  )
  await db.query(
    `INSERT INTO movies (id, root_folder_id, title, year, genres, has_file, created_at)
     VALUES ($1, $1, 'Silver River', 2022, '["Drama"]', true, now())`,
    [id]
  )
  await db.query(
    `INSERT INTO movie_files (movie_id, relative_path, size_bytes, created_at)
     VALUES ($1, $2, $3, now())`,
    [id, filename, (await readFile(join(folder, filename))).length]
  )
  await db.query("INSERT INTO tv_shows (id, title, created_at) VALUES ($1, 'Skyline', now())", [
    showId,
  ])
  await db.query(
    `INSERT INTO seasons (id, tv_show_id, season_number, episode_count, created_at)
     VALUES ($1, $2, 1, 1, now())`,
    [seasonId, showId]
  )
  await db.query(
    `INSERT INTO episodes (tv_show_id, season_id, season_number, episode_number, title, created_at)
     VALUES ($1, $2, 1, 1, 'Pilot', now())`,
    [showId, seasonId]
  )
  await db.query("INSERT INTO authors (id, name, created_at) VALUES ($1, 'Eli Cole', now())", [
    authorId,
  ])
  await db.query(
    `INSERT INTO books (id, author_id, title, requested, created_at)
     VALUES ($1, $2, 'The Orchard', true, now())`,
    [bookId, authorId]
  )
  await db.query("INSERT INTO artists (id, name, created_at) VALUES ($1, 'Daybreak', now())", [
    artistId,
  ])
  await db.query(
    `INSERT INTO albums (id, artist_id, title, requested, created_at)
     VALUES ($1, $2, 'Coastline', true, now())`,
    [albumId, artistId]
  )
  await db.query(
    `INSERT INTO tracks (album_id, title, track_number, created_at)
     VALUES ($1, 'Open Sea', 1, now())`,
    [albumId]
  )
}

async function checkLibrary(token) {
  async function entry(path, itemId, field, expected) {
    await request(path, 401)
    const items = await request(path, 200, token)
    assert.equal(items.find((item) => item.id === itemId)?.[field], expected, path)
    const detail = await request(path + '/' + itemId, 200, token)
    assert.equal(detail.id, itemId)
    assert.equal(detail[field], expected)
    await request(path + '/' + randomUUID(), 404, token)
    return detail
  }

  const show = await entry('/tvshows', showId, 'title', 'Skyline')
  assert.equal(show.seasons[0].id, seasonId)
  assert.equal(show.seasons[0].seasonNumber, 1)
  const season = await request('/tvshows/' + showId + '/season/1', 200, token)
  assert.equal(season.episodes[0].title, 'Pilot')
  assert.equal(season.episodes[0].episodeNumber, 1)
  const { episodeFile, qualityAssessment, ...overview } = season.episodes[0]
  assert.equal(episodeFile, null)
  assert.equal(qualityAssessment, null)
  assert.deepEqual(show.seasons[0].episodes, [overview])

  const author = await entry('/authors', authorId, 'name', 'Eli Cole')
  const book = await entry('/books', bookId, 'title', 'The Orchard')
  assert.equal(author.books[0].id, bookId)
  assert.equal(book.author.id, authorId)

  const artist = await entry('/artists', artistId, 'name', 'Daybreak')
  const album = await entry('/albums', albumId, 'title', 'Coastline')
  assert.equal(artist.albums[0].id, albumId)
  assert.equal(album.artistId, artistId)
  assert.equal(album.tracks[0].title, 'Open Sea')
  assert.equal(album.tracks[0].trackNumber, 1)
}

async function checkPlayback(fileId) {
  const api = 'http://' + bind + '/api/v1'
  const login = await fetch(api + '/login', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ email: reader, password }),
    signal: AbortSignal.timeout(30000),
  })
  assert.equal(login.status, 200)
  const session = login.headers.getSetCookie().find((value) => value.startsWith('hamster_session='))
  assert.ok(session, 'Missing session cookie')
  assert.match(session, /;\s*HttpOnly(?:;|$)/i)
  const cookie = session.split(';')[0]
  async function browser(path, status, method = 'GET', headers = {}) {
    const response = await fetch(api + path, {
      method,
      headers: { cookie, ...headers },
      signal: AbortSignal.timeout(30000),
    })
    assert.equal(response.status, status, method + ' ' + path + ' returned ' + response.status)
    return response
  }
  assert.equal((await (await browser('/me', 200)).json()).email, reader)
  const path = '/playback/movie/' + fileId
  await request(path, 401)
  const source = await readFile(join(folder, filename))
  const head = await browser(path, 200, 'HEAD')
  assert.equal(head.headers.get('accept-ranges'), 'bytes')
  assert.equal(Number(head.headers.get('content-length')), source.length)
  assert.equal(head.body, null)
  const fragment = await browser(path, 206, 'GET', { Range: 'bytes=5-31' })
  assert.equal(fragment.headers.get('content-range'), 'bytes 5-31/' + source.length)
  assert.deepEqual(Buffer.from(await fragment.arrayBuffer()), source.subarray(5, 32))
  await browser(path, 416, 'GET', { Range: 'bytes=' + source.length + '-' })
  const direct = await browser(path, 200)
  assert.deepEqual(Buffer.from(await direct.arrayBuffer()), source)

  const converted = await browser(path + '?transcode=1&start=0.1', 200)
  assert.match(converted.headers.get('content-type'), /^video\/mp4/)
  const probe = execFileSync(
    'ffprobe',
    [
      '-loglevel',
      'error',
      '-count_packets',
      '-show_entries',
      'stream=codec_name,nb_read_packets',
      '-of',
      'json',
      'pipe:0',
    ],
    { input: Buffer.from(await converted.arrayBuffer()), timeout: 15000 }
  )
  const { streams } = JSON.parse(probe)
  assert.deepEqual(streams.map((stream) => stream.codec_name).sort(), ['aac', 'h264'])
  assert.ok(streams.every((stream) => Number(stream.nb_read_packets) > 0))

  await browser('/logout', 403, 'POST')
  await browser('/me', 200)
  await browser('/logout', 204, 'POST', { 'X-Hamster': '1' })
  await browser('/me', 401)
  await browser(path, 401)
}

async function check() {
  await request('/movies', 401)
  await request('/dashboard', 401)
  await request('/login', 401, null, { email, password: 'wrong' })
  const member = await request('/login', 200, null, { email: reader, password })
  await request('/settings/overview', 403, member.token)
  // Edit on a title's details: members can neither read nor change its library settings.
  await request('/movies/' + id + '/settings', 403, member.token)
  const edit = await fetch('http://' + bind + '/api/v1/movies/' + id + '/settings', {
    method: 'PUT',
    headers: { Authorization: 'Bearer ' + member.token, 'Content-Type': 'application/json' },
    body: JSON.stringify({ monitored: true }),
    signal: AbortSignal.timeout(15000),
  })
  assert.equal(edit.status, 403, 'PUT /movies/{id}/settings returned ' + edit.status)
  // The sources behind Needs you on the dashboard.
  for (const path of ['/requests/pending', '/reports/count', '/system/health-summary'])
    await request(path, 403, member.token)
  await request('/scan-roots', 403, member.token)
  await request('/scan-preview', 403, member.token, { rootFolderId: id })
  await request('/storage', 403, member.token)
  await request('/files/music/regroup', 403, member.token)
  await request('/albums/' + albumId + '/regroup', 403, member.token, {})
  await request('/finder?q=x', 400, member.token)
  const found = await request('/finder?q=Silver', 200, member.token)
  assert.ok(found.some((row) => row.id === id && row.section === 'movies'))
  assert.ok((await request('/tonight?genre=Drama', 200, member.token)).some((row) => row.id === id))
  assert.deepEqual(await request('/user/resume', 200, member.token), [])
  assert.deepEqual(await request('/user/next', 200, member.token), [])
  assert.deepEqual(await request('/user/next?show=' + showId, 200, member.token), [])
  await request('/user/next?show=' + showId, 401)
  await request('/user/next?show=x', 400, member.token)
  const summary = await request('/dashboard', 200, member.token)
  assert.ok(summary.shelves.movies.owned >= 1)
  assert.ok(summary.recent.some((row) => row.id === id && row.title === 'Silver River'))
  assert.ok(summary.recent.length <= 12)
  const missing = await request(
    '/missing?sections=movies,tvshows,albums,books&q=&offset=0&sort=Media%20Type',
    200,
    member.token
  )
  assert.ok(!missing.items.some((row) => row.id === id))
  const list = await request('/movies', 200, member.token)
  const movie = list.find((item) => item.id === id)
  assert.equal(movie.title, 'Silver River')
  assert.deepEqual(movie.genres, ['Drama'])
  assert.equal(movie.hasFile, true)
  const details = await request('/movies/' + id, 200, member.token)
  assert.equal(details.movieFile.path, filename)
  assert.equal(details.rootFolder.id, id)
  await request('/movies/' + randomUUID(), 404, member.token)

  await checkLibrary(member.token)
  await checkPlayback(details.movieFile.id)
  const { token, user } = await request('/login', 200, null, { email, password })
  assert.equal(user.isAdmin, true)
  assert.equal(user.password, undefined)
  assert.deepEqual(await request('/me', 200, token), user)
  assert.equal(
    (
      await fetch('http://' + bind + '/api/v1/movies/' + id, {
        method: 'PUT',
        headers: { 'Authorization': 'Bearer ' + token, 'Content-Type': 'application/json' },
        body: JSON.stringify({ monitored: false }),
      })
    ).status,
    403
  )
  const storage = await request('/storage', 200, token)
  assert.ok(storage.sections.some((row) => row.section === 'movies' && row.bytes > 0))
  assert.ok(storage.folders.every((folder) => !('path' in folder)))
  const overview = await request('/settings/overview', 200, token)
  assert.ok(overview.counts.users >= 2 && overview.counts.folders >= 1)
  assert.ok(
    Object.values(overview.counts).every((value) => ['number', 'boolean'].includes(typeof value))
  )
  assert.deepEqual(Object.keys(overview).sort(), [
    'comicVineManaged',
    'counts',
    'enabledMediaTypes',
    'hasComicVineApiKey',
    'hasTmdbApiKey',
    'tmdbManaged',
  ])
  await request('/settings/naming-patterns', 200, token)
  await request('/settings/playback', 200, token)
  await request('/imports/roots', 200, token)
  // A read-only server never repairs albums, not even for administrators.
  await request('/files/music/regroup', 200, token)
  await request('/albums/' + albumId + '/regroup', 403, token, { apply: true })
  const roots = await request('/scan-roots', 200, token)
  assert.ok(roots.some((root) => root.id === id))
  await request('/scan-preview', 404, token, { rootFolderId: randomUUID() })
  const preview = await request('/scan-preview', 200, token, { rootFolderId: id })
  assert.deepEqual(preview.files, [
    { path: filename, title: 'Silver River', year: 2022, tmdb: null },
  ])
  assert.equal(preview.lookups, 0)
  assert.equal(preview.truncated, false)
  assert.deepEqual(await request('/movies', 200, token), list)
  await db.query('UPDATE users SET is_admin = false WHERE email=$1', [email])
  await request('/scan-roots', 403, token)
  await db.query('DELETE FROM users WHERE email=$1', [reader])
  await request('/me', 401, member.token)
  await request('/logout', 204, token, {})
  await request('/me', 401, token)
  console.log(
    'Passed scrypt, permissions, movie, TV, book and music libraries, local scan, Range playback, FFmpeg and cookie logout'
  )
}

let server
let seeded = false
let services
const browserTest = process.env.HAMSTER_BROWSER_TEST === '1'
const tmdbUrl = 'http://127.0.0.1:' + (await freePort()) + '/3'
try {
  await db.connect()
  assert.equal((await db.query('SELECT current_database() AS name')).rows[0].name, 'hamster_smoke')
  await db.query('BEGIN')
  await seed()
  if (browserTest) {
    // Chosen streaming services make every Explore card look up its offers.
    services = (
      await db.query(
        `INSERT INTO app_settings(key,value,created_at) SELECT 'selectedStreamingProviders','[8,9]',now()
         WHERE NOT EXISTS (SELECT FROM app_settings WHERE key='selectedStreamingProviders') RETURNING id`
      )
    ).rows[0]?.id
  }
  await db.query('COMMIT')
  seeded = true
  server = spawn(binary, [], {
    stdio: 'inherit',
    env: {
      ...process.env,
      HAMSTER_WRITABLE: 'false',
      HAMSTER_MEDIA_ROOT: folder,
      WEB_DIR: fileURLToPath(new URL('../web/dist', import.meta.url)),
      HAMSTER_JOBS: 'false',
      HAMSTER_AUTO_IMPORT: 'false',
      HAMSTER_NOTIFICATIONS: 'false',
      BIND_ADDR: bind,
      // The browser pass serves a slow TMDB mock; debug builds accept its URL.
      ...(browserTest
        ? { TMDB_API_KEY: 'smoke', HAMSTER_TMDB_URL: tmdbUrl }
        : { TMDB_API_KEY: '' }),
    },
  })
  await new Promise((resolve, reject) => {
    server.once('spawn', resolve)
    server.once('error', reject)
  })
  for (let attempt = 0; attempt < 100; attempt++) {
    assert.equal(server.exitCode, null, 'Server exited during startup')
    try {
      await request('/me', 401)
      break
    } catch (error) {
      if (error.cause?.code !== 'ECONNREFUSED' || attempt === 99) throw error
      await sleep(100)
    }
  }
  if (browserTest) {
    execFileSync('python3', [fileURLToPath(new URL('browser.py', import.meta.url))], {
      env: {
        ...process.env,
        TEST_EMAIL: email,
        TEST_PASSWORD: password,
        HAMSTER_TMDB_URL: tmdbUrl,
      },
      stdio: 'inherit',
      timeout: 900000,
    })
  }
  await check()
} finally {
  server?.kill()
  try {
    if (seeded) {
      // Child fixtures have ON DELETE CASCADE foreign keys.
      await db.query('DELETE FROM tv_shows WHERE id=$1', [showId])
      await db.query('DELETE FROM authors WHERE id=$1', [authorId])
      await db.query('DELETE FROM artists WHERE id=$1', [artistId])
      await db.query('DELETE FROM movies WHERE id=$1', [id])
      await db.query('DELETE FROM root_folders WHERE id=$1', [id])
      await db.query('DELETE FROM users WHERE email IN ($1, $2)', [email, reader])
      if (services) await db.query('DELETE FROM app_settings WHERE id=$1', [services])
    }
  } finally {
    await db.end()
    await rm(folder, { recursive: true, force: true })
  }
}
