import assert from 'node:assert/strict'
import { checkNewTitles } from './new-title.mjs'
import { checkWorkflows } from './workflows.mjs'
import { checkFormats } from './formats.mjs'
import { checkLongPaths } from './long-paths.mjs'
import { checkRegroup } from './regroup.mjs'
import { checkRequests, startProviders } from './requests.mjs'
import { checkFolderScan } from './scan.mjs'
import { checkBulkImport } from './bulk-import.mjs'
import { checkBulkUndo } from './bulk-undo.mjs'
import { checkListUndo } from './list-undo.mjs'
import { checkIdLookups } from './id-lookups.mjs'
import { checkMaybeListed } from './maybe-listed.mjs'
import { checkKeptImports } from './kept-imports.mjs'
import { checkUndoPreview } from './undo-preview.mjs'
import { checkDraftUpgrade } from './draft-upgrade.mjs'
import { checkFolderRecovery } from './folder-recovery.mjs'
import { spawn, spawnSync, execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { createHash, randomUUID } from 'node:crypto'
import { mkdtemp, mkdir, rm, readFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { setTimeout as sleep } from 'node:timers/promises'
import pg from 'pg'
import { checkOutage } from './outage.mjs'
import { passwordHash } from './password.mjs'
import { freePort } from './ports.mjs'
import { checkStaleTab } from './stale-tab.mjs'
import { setupSteps } from '../web/src/settingsStatus.ts'

const url = new URL(process.env.DATABASE_URL)
assert.ok(['localhost', '127.0.0.1'].includes(url.hostname))
assert.equal(url.pathname, '/hamster_smoke')
assert.equal(url.search, '')
const db = new pg.Client({ connectionString: url.href })
const database = 'hamster_fresh_' + randomUUID().replaceAll('-', '')
url.pathname = '/' + database
const recovery = 'hamster_recovery_' + randomUUID().replaceAll('-', '')
const recoveryUrl = new URL('/' + recovery, url)
let hasRecovery = false
const dir = await mkdtemp(join(tmpdir(), 'hamster-fresh-'))
const binary = fileURLToPath(new URL('../target/debug/hamster-server', import.meta.url))
const clientId = randomUUID()
const email = 'admin@example.test'
const password = randomUUID()
const env = {
  ...process.env,
  DATABASE_URL: '',
  DB_HOST: url.hostname,
  DB_PORT: url.port || '5432',
  DB_USER: decodeURIComponent(url.username),
  DB_PASSWORD: decodeURIComponent(url.password),
  DB_DATABASE: database,
  HAMSTER_RESTORE_URL: recoveryUrl.href,
  BACKUP_PATH: join(dir, 'backups'),
  HAMSTER_WRITABLE: 'true',
  HAMSTER_JOBS: 'false',
  HAMSTER_NOTIFICATIONS: 'false',
  TMDB_API_KEY: '',
  ...(await startProviders()),
  HAMSTER_MEDIA_ROOT: join(dir, 'media'),
  HAMSTER_DOWNLOAD_ROOT: join(dir, 'downloads'),
  BIND_ADDR: '127.0.0.1:' + (await freePort()),
}
const base = 'http://' + env.BIND_ADDR
let token
async function api(path, body, method = body ? 'POST' : 'GET', expected = 200, session = token) {
  const res = await fetch(base + '/api/v1/' + path, {
    method,
    headers: {
      'Content-Type': 'application/json',
      ...(session ? { Authorization: 'Bearer ' + session } : {}),
    },
    body: JSON.stringify(body),
    signal: AbortSignal.timeout(30000),
  })
  if (res.status !== expected)
    throw new Error(
      method + ' ' + path + ' returned ' + res.status + ' (expected ' + expected + ')'
    )
  return res.status === 204 ? null : res.ok ? res.json() : res.json().catch(() => null)
}
let server
let created = false
try {
  await db.connect()
  await db.query('CREATE DATABASE ' + database)
  created = true
  await db.query('CREATE DATABASE ' + recovery)
  hasRecovery = true
  await mkdir(env.BACKUP_PATH)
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
  const reset = (account, value, writable = 'true') =>
    spawnSync(binary, ['--reset-password', account], {
      env: { ...env, HAMSTER_WRITABLE: writable },
      input: value + '\n',
      timeout: 15000,
    }).status
  assert.equal(reset(email, 'short'), 1)
  assert.equal(reset('absent@example.test', password), 1)
  assert.equal(reset(email, password, 'false'), 1)
  assert.equal(reset(email, randomUUID()), 0)
  assert.equal(reset(email, password), 0)
  const fresh = new pg.Client({ connectionString: url.href })
  await fresh.connect()
  try {
    await fresh.query(
      "INSERT INTO download_clients (id,name,type,enabled,settings,created_at) VALUES ($1,'Fixture','sabnzbd',false,$2,now())",
      [clientId, { localPath: env.HAMSTER_DOWNLOAD_ROOT }]
    )
    // Exercise a populated pre-versions schema in this disposable database only.
    const run = (flag, expected, message) => {
      const result = spawnSync(binary, [flag], { env, encoding: 'utf8', timeout: 15000 })
      assert.equal(result.status, expected, result.stderr)
      if (message) assert.match(result.stderr, message)
    }
    const count = async () => (await fresh.query('SELECT count(*)::int AS n FROM adonis_schema')).rows[0].n
    run('--check', 0)
    assert.equal((await fresh.query("SELECT to_regclass('adonis_schema') AS t")).rows[0].t, null)
    const sessionTable = async () =>
      (await fresh.query("SELECT to_regclass('hamster_sessions') AS t")).rows[0].t
    assert.equal(await sessionTable(), 'hamster_sessions')
    const fileIndexes = async () =>
      (
        await fresh.query(
          "SELECT array_remove(ARRAY[to_regclass('book_files_book_id_index')::text, to_regclass('episode_files_episode_id_index')::text, to_regclass('track_files_track_id_index')::text], NULL) AS i"
        )
      ).rows[0].i.length
    assert.equal(await fileIndexes(), 3)
    // The tables in schema.sql and the upgrades must stay identical.
    const tableDefinition = async (table) =>
      (
        await fresh.query(`
          SELECT a.attname AS name, format_type(a.atttypid,a.atttypmod) AS def, a.attnotnull AS required,
            pg_get_expr(d.adbin,d.adrelid) AS value
          FROM pg_attribute a LEFT JOIN pg_attrdef d ON d.adrelid=a.attrelid AND d.adnum=a.attnum
          WHERE a.attrelid=to_regclass($1) AND a.attnum>0 AND NOT a.attisdropped
          UNION ALL SELECT conname, pg_get_constraintdef(oid), NULL, NULL FROM pg_constraint
          WHERE conrelid=to_regclass($1)
          UNION ALL SELECT indexname, indexdef, NULL, NULL FROM pg_indexes WHERE tablename=$1
          ORDER BY 1, 2`, [table])
      ).rows
    const added = ['user_watched', 'problem_reports', 'webhooks', 'notification_providers']
    added.push('folder_checks', 'folder_check_titles', 'folder_check_files')
    const addedSchema = async () => Promise.all(added.map(tableDefinition))
    const expectedSchema = await addedSchema()
    assert.ok(expectedSchema.every((rows) => rows.length > 10))
    const dropAdded = () =>
      fresh.query(`DROP TABLE user_watched, problem_reports;
        ALTER TABLE webhooks DROP COLUMN on_problem_reported;
        ALTER TABLE notification_providers DROP COLUMN on_problem_reported`)
    const dropFolderChecks = () =>
      fresh.query('DROP TABLE folder_check_files, folder_check_titles, folder_checks')
    await dropAdded()
    await dropFolderChecks()
    run('--check', 0)
    await fresh.query('DROP TABLE hamster_sessions')
    await fresh.query('DROP INDEX episode_files_episode_id_index, track_files_track_id_index')
    assert.equal(await fileIndexes(), 1)
    run('--migrate', 0)
    assert.equal(await sessionTable(), 'hamster_sessions')
    assert.equal(await fileIndexes(), 3)
    // Paths have no length limit. Upgrades widen the old columns and keep every stored path.
    const pathTables = ['movie_files', 'episode_files', 'book_files', 'media_versions']
    const pathSchema = async () => Promise.all(pathTables.map(tableDefinition))
    const expectedPaths = await pathSchema()
    for (const rows of expectedPaths)
      assert.equal(rows.find((row) => row.name === 'relative_path').def, 'text')
    const narrowPaths = () =>
      fresh.query(
        pathTables
          .map((table) => `ALTER TABLE ${table} ALTER COLUMN relative_path TYPE varchar(255);`)
          .join('')
      )
    // Existing links: the longest path that fitted, in composed and decomposed Unicode.
    const kept = ['Größe/', 'Größe/'.normalize('NFD')].map((name) => name.padEnd(251, '架') + '.mkv')
    const film = (
      await fresh.query("INSERT INTO movies(title,has_file,created_at) VALUES('Kept',true,now()) RETURNING id")
    ).rows[0].id
    await fresh.query(
      `INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at)
       SELECT $1,p,1,now() FROM unnest($2::text[]) p`,
      [film, kept]
    )
    await fresh.query(
      `INSERT INTO media_versions(movie_id,label,status,relative_path,created_at)
       VALUES($1,'Ready','ready',$2,now()),($1,'Waiting','queued',NULL,now())`,
      [film, kept[0]]
    )
    const links = async () =>
      (
        // Upgrades may add empty columns. What was stored must not change.
        await fresh.query(`SELECT jsonb_strip_nulls(to_jsonb(f)) AS row FROM movie_files f
          UNION ALL SELECT jsonb_strip_nulls(to_jsonb(v)) FROM media_versions v ORDER BY 1`)
      ).rows
    const before = await links()
    assert.equal(before.length, 4)
    // Storage stays in place: the upgrade must not rewrite large tables.
    const storage = async () =>
      (await fresh.query("SELECT pg_relation_filenode('movie_files') AS node")).rows[0].node
    await narrowPaths()
    const node = await storage()
    run('--check', 0)
    assert.notDeepEqual(await pathSchema(), expectedPaths)
    run('--migrate', 0)
    assert.deepEqual(await pathSchema(), expectedPaths)
    assert.deepEqual(await links(), before)
    assert.equal(await storage(), node)
    assert.deepEqual(await addedSchema(), expectedSchema)
    await fresh.query('DROP TABLE hamster_sessions')
    await dropAdded()
    await dropFolderChecks()
    await fresh.query('UPDATE hamster_schema SET version=67')
    run('--migrate', 1, /Unsupported/)
    await fresh.query('UPDATE hamster_schema SET version=66')
    await fresh.query('DELETE FROM media_versions')
    const films = await links()
    await narrowPaths()
    // Simulate the migration history of an existing installation.
    const history = await readFile(new URL('../crates/server/src/previous-migrations.txt', import.meta.url), 'utf8')
    await fresh.query('CREATE TABLE adonis_schema (id serial PRIMARY KEY, name text NOT NULL, batch integer NOT NULL, migration_time timestamptz)')
    run('--check', 1, /Ambiguous/)
    await fresh.query('DROP TABLE hamster_schema')
    await fresh.query('INSERT INTO adonis_schema(name,batch) SELECT unnest($1::text[]), 1', [history.trim().split(/\r?\n/)])
    run('--check', 0)
    await fresh.query(`
      DROP TABLE media_versions, version_profiles;
      ALTER TABLE movie_files DROP COLUMN version_label;
      ALTER TABLE episode_files DROP COLUMN version_label;
      DROP INDEX downloads_client_external_id_active_unique;
      ALTER TABLE authors DROP COLUMN kind, DROP COLUMN external_id;
      ALTER TABLE books DROP COLUMN kind, DROP COLUMN issue, DROP COLUMN narrator,
        DROP COLUMN duration_minutes;
      ALTER TABLE book_files DROP COLUMN part_number;
      ALTER TABLE movies DROP COLUMN kind, DROP COLUMN artist_name, DROP COLUMN musicbrainz_id;
      DELETE FROM adonis_schema WHERE id > 61;
      INSERT INTO downloads (download_client_id, external_id, title, created_at)
        SELECT id, 'duplicate', 'fixture', now() FROM download_clients CROSS JOIN generate_series(1,2);
    `)
    run('--check', 1, /Pending migrations/)
    run('--migrate', 1, /unique index|duplicate key/)
    assert.equal(await count(), 61)
    assert.equal((await fresh.query("SELECT to_regclass('media_versions') AS t")).rows[0].t, null)
    assert.equal((await fresh.query('SELECT * FROM downloads')).rowCount, 2)
    await fresh.query("DELETE FROM downloads WHERE external_id='duplicate'")
    run('--migrate', 0)
    run('--migrate', 0)
    assert.equal(await count(), 66)
    assert.equal(await sessionTable(), 'hamster_sessions')
    assert.deepEqual(await addedSchema(), expectedSchema)
    for (const [i, rows] of (await pathSchema()).entries())
      assert.deepEqual(
        rows.find((row) => row.name === 'relative_path'),
        expectedPaths[i].find((row) => row.name === 'relative_path')
      )
    assert.deepEqual(await links(), films)
    await fresh.query('DELETE FROM movies WHERE id=$1', [film])
    await fresh.query("INSERT INTO adonis_schema(name,batch) VALUES ('future',3)")
    run('--migrate', 1, /Unsupported/)
    await fresh.query("DELETE FROM adonis_schema WHERE name='future'")
    run('--check', 0)
    const { rows } = await fresh.query('SELECT password FROM users WHERE is_admin')
    const salt = Buffer.from(rows[0].password.split('$')[3], 'base64')
    assert.equal(salt.length, 16)
    assert.equal(rows[0].password, passwordHash(password, salt))
  } finally {
    await fresh.end()
  }
  async function start() {
    server = spawn(binary, [], { env, stdio: 'inherit' })
    for (let i = 0; i < 80; i++) {
      assert.equal(server.exitCode, null)
      if (await fetch(base + '/health').then((r) => r.ok).catch(() => false)) return
      await sleep(100)
    }
    throw new Error('Server did not start')
  }
  async function restart() {
    const stopped = once(server, 'exit')
    server.kill()
    await stopped
    await start()
  }
  await start()
  const { audit } = await import('./routes.mjs')
  await audit(base)
  token = (await api('login', { email, password })).token
  assert.deepEqual(await api('capabilities'), {
    writable: true,
    jobs: false,
    media: ['music', 'movies', 'tv', 'books'],
  })
  // A fresh install starts with conventional profiles, and new titles get the first per media type.
  const seeded = await api('qualityprofiles')
  assert.deepEqual(seeded.map((p) => p.mediaType + ' ' + p.name).sort(), [
    'books Audiobook',
    'books eBook',
    'movies HD-1080p',
    'movies Ultra-HD',
    'music Lossless',
    'music Standard',
    'tv HD-1080p',
    'tv Ultra-HD',
  ])
  const starter = (media, name) => seeded.find((p) => p.mediaType === media && p.name === name).id
  assert.deepEqual(await api('qualityprofiles/defaults'), {
    movies: starter('movies', 'HD-1080p'),
    tv: starter('tv', 'HD-1080p'),
    music: starter('music', 'Standard'),
    books: starter('books', 'eBook'),
  })
  const memberEmail = 'member@example.test'
  const member = await api('users', { email: memberEmail, password, isAdmin: false }, 'POST', 201)
  await api('settings/local-access', { userId: member.id, enabled: true }, 'PUT')
  const browser = async (path, cookie, body) =>
    fetch(base + '/api/v1/' + path, {
      method: body ? 'POST' : 'GET',
      headers: {
        'X-Hamster': '1',
        'Content-Type': 'application/json',
        ...(cookie ? { cookie } : {}),
      },
      body: JSON.stringify(body),
    })
  const signin = await browser('login', null, { email: memberEmail, password })
  const cookie = signin.headers.get('set-cookie').split(';')[0]
  assert.equal((await browser('settings/local-access', cookie)).status, 403)
  const enrolled = await browser('user/household', cookie, {})
  assert.equal(enrolled.status, 200)
  const extended = enrolled.headers.get('set-cookie').split(';')[0]
  assert.equal((await browser('me', cookie)).status, 401)
  assert.equal((await browser('me', extended)).status, 200)
  const standard = (await browser('login', null, { email, password })).headers.get('set-cookie').split(';')[0]
  await restart()
  assert.equal((await api('me')).email, email)
  assert.equal((await (await browser('me', standard)).json()).email, email)
  assert.equal((await (await browser('me', extended)).json()).email, memberEmail)
  assert.equal((await browser('logout', standard, {})).status, 204)
  await api('settings/local-access', { enabled: false }, 'PUT')
  assert.equal((await browser('me', extended)).status, 401)
  const authDb = new pg.Client({ connectionString: url.href })
  await authDb.connect()
  try {
    const stale = (await api('login', { email: memberEmail, password })).token
    const digest = createHash('sha256').update(stale).digest()
    const result = await authDb.query(
      "UPDATE hamster_sessions SET expires_at=now() WHERE token_hash=$1", [digest]
    )
    assert.equal(result.rowCount, 1)
    await api('me', undefined, 'GET', 401, stale)
    const resetToken = (await api('login', { email: memberEmail, password })).token
    assert.equal(reset(memberEmail, password), 0)
    await restart()
    await api('me', undefined, 'GET', 401, resetToken)
    assert.equal((await browser('me', standard)).status, 401)
    assert.equal((await browser('me', extended)).status, 401)
    const local = (path, headers = {}, method = 'GET') =>
      fetch(base + '/api/v1/' + path, { headers, method })
    assert.equal((await local('me')).status, 401)
    // An existing 1.x setting takes effect without re-enrollment.
    await authDb.query("INSERT INTO app_settings(key,value,created_at) VALUES('localAccess',$1,now())",
      [{ enabled: true, userId: member.id }])
    await restart()
    const identity = await local('me')
    assert.equal(identity.headers.has('set-cookie'), false)
    const who = await identity.json()
    assert.equal(who.id, member.id)
    assert.equal(who.localAccess, true)
    assert.equal((await api('me')).email, email)
    assert.equal((await local('capabilities')).status, 200)
    assert.equal((await local('users')).status, 403)
    assert.equal((await local('user/household', { 'X-Hamster': '1' }, 'POST')).status, 403)
    assert.equal((await local('apikeys')).status, 403)
    assert.equal((await local('user/profile', {}, 'PUT')).status, 403)
    assert.equal((await local('me', { 'Sec-Fetch-Site': 'cross-site' })).status, 403)
    for (const headers of [
      { 'X-Forwarded-For': '203.0.113.4, 192.168.10.2' },
      { 'X-Real-IP': '203.0.113.4' },
      { Forwarded: 'for=unknown' },
      { 'X-Forwarded-Proto': 'https' },
      { Authorization: 'Bearer invalid' },
    ]) assert.equal((await local('me', headers)).status, 401)
    assert.equal((await local('movies', { 'X-Api-Key': 'invalid' })).status, 401)
    const cleared = await browser('me', standard)
    assert.equal((await cleared.json()).id, member.id)
    assert.match(cleared.headers.get('set-cookie'), /Max-Age=0/)
    assert.equal((await browser('capabilities', standard)).status, 401)
    const legacy = async (userId) =>
      authDb.query("UPDATE app_settings SET value=$1 WHERE key='localAccess'", [{ enabled: true, userId }])
    await authDb.query("UPDATE app_settings SET value=$1 WHERE key='localAccess'", [{ enabled: true }])
    assert.equal((await local('me')).status, 401)
    await legacy(randomUUID())
    assert.equal((await local('me')).status, 401)
    await legacy(null)
    assert.equal((await (await local('me')).json()).email, email)
    assert.equal((await local('settings/network-access')).status, 403)
    assert.equal((await local('users', { 'X-Hamster': '1' }, 'POST')).status, 403)
    await api('settings/network-access', { enabled: true, userId: randomUUID() }, 'PUT', 422)
    const memberToken = (await api('login', { email: memberEmail, password })).token
    await api('settings/network-access', { enabled: false }, 'PUT', 403, memberToken)
    assert.equal((await api('me', undefined, 'GET', 200, memberToken)).id, member.id)
    await api('settings/network-access', { enabled: true, userId: member.id }, 'PUT')
    assert.equal((await api('settings/network-access')).options.userId, member.id)
    assert.equal((await (await local('me')).json()).id, member.id)
    await api('settings/network-access', { enabled: false }, 'PUT')
    assert.equal((await local('me')).status, 401)
  } finally {
    await authDb.end()
  }
  await api(
    'settings/subtitle-pruning',
    { enabled: true, maxTracks: 4, keepLanguages: ['deu', 'eng'] },
    'PUT'
  )
  assert.equal((await api('settings/subtitle-pruning')).options.maxTracks, 4)
  await api('settings/media-type', { mediaType: 'books', enabled: false })
  assert.ok(!(await api('capabilities')).media.includes('books'))
  await api('settings/media-type', { mediaType: 'books', enabled: true })
  const key = await api('apikeys', { name: 'Catalog' }, 'POST', 201)
  const lookup = async (path) =>
    (await fetch(base + '/api/v1/' + path, { headers: { 'X-Api-Key': key.key } })).status
  assert.equal(await lookup('movies'), 200)
  assert.equal(await lookup('settings'), 403)
  await api('apikeys/' + key.id, undefined, 'DELETE', 204)
  assert.equal(await lookup('movies'), 401)
  // The dashboard's first-run checklist reads the same overview as Settings.
  const pending = async () =>
    setupSteps(await api('settings/overview'))
      .filter((step) => !step.done)
      .map((step) => step.key)
  // --init seeds quality profiles, so a fresh install starts one step in.
  assert.deepEqual(await pending(), ['folders', 'metadata', 'indexers', 'clients'])
  const media = env.HAMSTER_MEDIA_ROOT
  const root = await api('rootfolders', { mediaType: 'movies', path: media, name: 'Movies' })
  assert.deepEqual(await pending(), ['metadata', 'indexers', 'clients'])
  const movie = await api(
    'discovery',
    { kind: 'movies', rootFolderId: root.id, title: 'Bright River', year: 2025 },
    'POST',
    201
  )
  await api('movies/' + movie.id, { monitored: true }, 'PUT')
  assert.equal((await api('movies/' + movie.id)).monitored, true)
  // Members report problems and see only their own. The inbox is for administrators.
  {
    const asMember = (await api('login', { email: memberEmail, password })).token
    const send = (session, reason, note) =>
      api('reports', { section: 'movies', id: movie.id, reason, note }, 'POST', 200, session)
    const own = await send(asMember, 'subtitles', 'Too late')
    assert.equal((await send(asMember, 'subtitles')).merged, true)
    await send(token, 'details')
    await api('reports', { section: 'movies', id: movie.id, reason: 'nope' }, 'POST', 422, asMember)
    for (const path of ['reports', 'reports?resolved=true', 'reports/count'])
      await api(path, undefined, 'GET', 403, asMember)
    for (const path of ['reports/resolve', 'reports/reopen'])
      await api(path, { ids: [own.id] }, 'POST', 403, asMember)
    assert.equal((await api('reports/count')).open, 1)
    const inbox = await api('reports')
    assert.equal(inbox.total, 2)
    assert.deepEqual(inbox.items.map((r) => r.reporter).sort(), [email, memberEmail].sort())
    await api('reports/resolve', { ids: [own.id], reply: 'Fixed.' })
    const mine = await api('me/reports', undefined, 'GET', 200, asMember)
    assert.deepEqual(
      mine.items.map((r) => [r.id, r.note, r.reply, 'reporter' in r]),
      [[own.id, 'Too late', 'Fixed.', false]]
    )
    assert.equal((await api('reports?resolved=true')).items[0].id, own.id)
  }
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
  const client = 'downloadclients/' + clientId
  assert.equal((await api(client + '/browse')).items[0].name, source)
  const copy = await fetch(
    base + '/api/v1/' + client + '/download?path=' + encodeURIComponent(source),
    { headers: { Authorization: 'Bearer ' + token } }
  )
  assert.equal(copy.status, 200)
  assert.deepEqual(Buffer.from(await copy.arrayBuffer()), await readFile(original))
  const plan = await api(client + '/import', { kind: 'movie', path: source, targetId: movie.id })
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
    'settings/naming-patterns',
    'settings/playback',
    'calendar',
    'calendar?unmonitored=true',
    'tracks/files',
    'settings/accounts/simkl',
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
  const fixtures = new pg.Client({ connectionString: url.href })
  await fixtures.connect()
  try {
    await checkOutage(api, fixtures, env)
    const viewer = await api('login', { email: memberEmail, password })
    await checkWorkflows(api, fixtures, env, viewer, root.id, original)
    await checkNewTitles(api, fixtures, env, viewer)
    await checkFormats(api, base, fixtures, env, viewer)
    await checkLongPaths(api, base, fixtures, env, viewer, { email, password }, original)
    await checkRegroup(api, base, fixtures, env, viewer)
    await checkRequests(api, base, fixtures, viewer, password)
    await checkFolderScan(api, fixtures, env, viewer)
    await checkBulkImport(api, fixtures, env, viewer)
    await checkBulkUndo(api, fixtures, env, { ...viewer, email: memberEmail }, token)
    await checkListUndo(api, fixtures, env, viewer, token)
    await checkIdLookups(api, fixtures, env)
    await checkMaybeListed(api, fixtures, env)
    await checkKeptImports(api, fixtures, env)
    await checkUndoPreview(api, fixtures, env, password)
    await checkDraftUpgrade(binary, db, env, url, password)
    await checkFolderRecovery(api, fixtures, env, restart)
  } finally {
    await fixtures.end()
  }
  await checkStaleTab(api, base, url.href, password)
  const { backup } = await api('system/backup', {}, 'POST', 201)
  const archive = 'system/backup/' + backup.name
  const confirm = { confirm: backup.name }
  assert.equal((await api(archive + '/restore', confirm)).database, recovery)
  await api(archive + '/restore', confirm, 'POST', 409)
  const restored = new pg.Client({ connectionString: recoveryUrl.href })
  await restored.connect()
  try {
    assert.equal((await restored.query('SELECT * FROM hamster_sessions')).rowCount, 0)
    assert.equal(
      (await restored.query('SELECT title FROM movies WHERE id=$1', [movie.id])).rows[0].title,
      'Bright River'
    )
  } finally {
    await restored.end()
  }
  await api(archive, confirm, 'DELETE', 204)
  assert.equal((await api('system/backup')).backups.length, 0)
  console.log(
    'Passed backup, isolated restore, Rust initialization, scrypt password verification, admin settings, manual addition, monitoring, import, playback and activity'
  )
} finally {
  server?.kill()
  if (hasRecovery) await db.query('DROP DATABASE ' + recovery + ' WITH (FORCE)')
  if (created) await db.query('DROP DATABASE ' + database + ' WITH (FORCE)')
  await db.end()
  await rm(dir, { recursive: true, force: true })
}
