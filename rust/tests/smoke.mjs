// Run from a checkout with npm ci, cargo build, and the original Adonis migrations
// applied to a dedicated local hamster_smoke database. No external API required.
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { mkdtemp, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { Scrypt } from '@adonisjs/hash/drivers/scrypt'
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
  const hash = await new Scrypt({
    cost: 16384,
    blockSize: 8,
    parallelization: 1,
    maxMemory: 33554432,
  }).make(password)
  await writeFile(join(folder, filename), 'example')
  await writeFile(join(folder, 'notes.txt'), 'ignore')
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
     VALUES ($1, $2, 7, now())`,
    [id, filename]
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

async function check() {
  await request('/movies', 401)
  await request('/login', 401, null, { email, password: 'wrong' })
  const member = await request('/login', 200, null, { email: reader, password })
  await request('/scan-roots', 403, member.token)
  await request('/scan-preview', 403, member.token, { rootFolderId: id })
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
  const { token, user } = await request('/login', 200, null, { email, password })
  assert.equal(user.isAdmin, true)
  assert.equal(user.password, undefined)
  assert.deepEqual(await request('/me', 200, token), user)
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
    'Passed Adonis scrypt, permissions, movie, TV, book and music libraries, local scan and logout'
  )
}

let server
let seeded = false
try {
  await db.connect()
  assert.equal((await db.query('SELECT current_database() AS name')).rows[0].name, 'hamster_smoke')
  await db.query('BEGIN')
  await seed()
  await db.query('COMMIT')
  seeded = true
  server = spawn(binary, [], {
    stdio: 'inherit',
    env: { ...process.env, BIND_ADDR: bind, TMDB_API_KEY: '' },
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
    }
  } finally {
    await db.end()
    await rm(folder, { recursive: true, force: true })
  }
}
