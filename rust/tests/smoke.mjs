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
  console.log('Passed Adonis scrypt, permissions, movie list/detail, local scan and logout')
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
      await db.query('DELETE FROM movies WHERE id=$1', [id])
      await db.query('DELETE FROM root_folders WHERE id=$1', [id])
      await db.query('DELETE FROM users WHERE email IN ($1, $2)', [email, reader])
    }
  } finally {
    await db.end()
    await rm(folder, { recursive: true, force: true })
  }
}
