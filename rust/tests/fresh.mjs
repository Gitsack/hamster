// Exercise a clean installation with no Adonis process or external metadata.
import assert from 'node:assert/strict'
import { spawn, spawnSync, execFileSync } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { mkdtemp, mkdir, rm, readFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { setTimeout as sleep } from 'node:timers/promises'
import pg from 'pg'
import { Scrypt } from '@adonisjs/hash/drivers/scrypt'

const url = new URL(process.env.DATABASE_URL)
assert.ok(['localhost', '127.0.0.1'].includes(url.hostname))
assert.equal(url.pathname, '/hamster_smoke')
assert.equal(url.search, '')
const db = new pg.Client({ connectionString: url.href })
const database = 'hamster_fresh_' + randomUUID().replaceAll('-', '')
url.pathname = '/' + database
const dir = await mkdtemp(join(tmpdir(), 'hamster-fresh-'))
const binary = fileURLToPath(new URL('../target/debug/hamster-server', import.meta.url))
const email = 'admin@example.test'
const password = randomUUID()
const env = {
  ...process.env,
  DATABASE_URL: url.href,
  HAMSTER_WRITABLE: 'true',
  HAMSTER_JOBS: 'false',
  HAMSTER_NOTIFICATIONS: 'false',
  HAMSTER_MEDIA_ROOT: join(dir, 'media'),
  HAMSTER_DOWNLOAD_ROOT: join(dir, 'downloads'),
  BIND_ADDR: '127.0.0.1:43338',
}
const base = 'http://' + env.BIND_ADDR
let token
async function api(path, body, method = body ? 'POST' : 'GET', expected = 200) {
  const res = await fetch(base + '/api/v1/' + path, {
    method,
    headers: {
      'Content-Type': 'application/json',
      ...(token ? { Authorization: 'Bearer ' + token } : {}),
    },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(30000),
  })
  if (res.status !== expected)
    throw new Error(
      method + ' ' + path + ' returned ' + res.status + ' (expected ' + expected + ')'
    )
  return res.status === 204 ? null : res.json()
}
let server
let created = false
try {
  await db.connect()
  await db.query('CREATE DATABASE ' + database)
  created = true
  await mkdir(env.HAMSTER_MEDIA_ROOT)
  await mkdir(env.HAMSTER_DOWNLOAD_ROOT)
  const init = () =>
    spawnSync(binary, ['--init', email], {
      env,
      input: password + '\n',
      encoding: 'utf8',
      timeout: 30000,
    })
  const first = init()
  assert.equal(first.status, 0, first.stderr)
  assert.equal(init().status, 1, 'Must refuse an existing database')
  const fresh = new pg.Client({ connectionString: url.href })
  await fresh.connect()
  try {
    const { rows } = await fresh.query('SELECT password FROM users WHERE is_admin')
    assert.ok(
      await new Scrypt({
        cost: 16384,
        blockSize: 8,
        parallelization: 1,
        maxMemory: 33554432,
      }).verify(rows[0].password, password)
    )
  } finally {
    await fresh.end()
  }
  server = spawn(binary, [], { env, stdio: 'inherit' })
  for (let i = 0; i < 80; i++) {
    assert.equal(server.exitCode, null)
    if (
      await fetch(base + '/health')
        .then((r) => r.ok)
        .catch(() => false)
    )
      break
    await sleep(100)
  }
  const { audit } = await import('./routes.mjs')
  await audit(base)
  token = (await api('login', { email, password })).token
  assert.deepEqual(await api('capabilities'), {
    writable: true,
    jobs: false,
    media: ['music', 'movies', 'tv', 'books'],
  })
  const key = await api('apikeys', { name: 'Catalog' }, 'POST', 201)
  const lookup = async (path) =>
    (await fetch(base + '/api/v1/' + path, { headers: { 'X-Api-Key': key.key } })).status
  assert.equal(await lookup('movies'), 200)
  assert.equal(await lookup('settings'), 403)
  await api('apikeys/' + key.id, undefined, 'DELETE', 204)
  assert.equal(await lookup('movies'), 401)
  const media = env.HAMSTER_MEDIA_ROOT
  const root = await api('rootfolders', { mediaType: 'movies', path: media, name: 'Movies' })
  const movie = await api(
    'discovery',
    { kind: 'movies', rootFolderId: root.id, title: 'Bright River', year: 2025 },
    'POST',
    201
  )
  await api('movies/' + movie.id, { monitored: true }, 'PUT')
  assert.equal((await api('movies/' + movie.id)).monitored, true)
  const source = 'Bright River (2025).mp4'
  const original = join(env.HAMSTER_DOWNLOAD_ROOT, source)
  execFileSync('ffmpeg', [
    '-v',
    'error',
    '-f',
    'lavfi',
    '-i',
    'color=c=red:s=64x64:d=1',
    '-c:v',
    'libx264',
    original,
  ])
  const plan = await api('imports/preview', { kind: 'movie', source, targetId: movie.id })
  const result = await api('imports/confirm', { token: plan.token })
  assert.equal((await api('movies/' + movie.id)).movieFile.id, result.fileId)
  assert.deepEqual(await readFile(join(media, source)), await readFile(original))
  const stream = await fetch(base + '/api/v1/playback/movie/' + result.fileId, {
    headers: { Authorization: 'Bearer ' + token, Range: 'bytes=0-63' },
  })
  assert.equal(stream.status, 206)
  assert.deepEqual(
    Buffer.from(await stream.arrayBuffer()),
    (await readFile(original)).subarray(0, 64)
  )
  for (const path of [
    'calendar',
    'calendar?unmonitored=true',
    'queue',
    'queue/failed',
    'queue/completed',
    'activity/counts',
    'history',
    'history/summary',
    'users',
    'settings',
    'downloadclients',
    'indexers',
    'qualityprofiles',
    'tags',
    'import-lists',
    'versionprofiles',
    'unmatched',
    'unmatched/stats',
    'blacklist',
    'me/watchlist',
    'me/requests',
    'requests/pending',
    'customformats',
    'notifications',
    'webhooks',
    'mediaservers',
  ])
    await api(path)
  console.log(
    'Passed Rust initialization, Adonis password verification, admin settings, manual addition, monitoring, import, playback and activity'
  )
} finally {
  server?.kill()
  if (created) await db.query('DROP DATABASE ' + database + ' WITH (FORCE)')
  await db.end()
  await rm(dir, { recursive: true, force: true })
}
