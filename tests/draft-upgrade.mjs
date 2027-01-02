// Test databases from drafts of "Add a folder" lack columns that say what may be undone. The
// server must not touch them, and scripts/upgrade-draft-folder-checks.sql must keep everything.
// Every case is a copy of one disposable database with an undo that stopped halfway. Called by
// fresh.mjs, with TMDB served by requests.mjs.
import assert from 'node:assert/strict'
import { spawn, spawnSync } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { once } from 'node:events'
import { readFileSync } from 'node:fs'
import { mkdir, rm, utimes, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import pg from 'pg'
import { freePort } from './ports.mjs'

const script = fileURLToPath(new URL('../scripts/upgrade-draft-folder-checks.sql', import.meta.url))
const at = 'imports/folders'

export async function checkDraftUpgrade(binary, admin, common, url, password) {
  const email = 'draft@example.test'
  const names = []
  const address = (name) => new URL('/' + name, url).href
  const copy = async (from) => {
    const name = 'hamster_draft_' + randomUUID().replaceAll('-', '')
    await admin.query(`CREATE DATABASE ${name}${from ? ' TEMPLATE ' + from : ''}`)
    names.push(name)
    return name
  }
  const ask = async (name, sql, values) => {
    const db = new pg.Client({ connectionString: address(name) })
    await db.connect()
    try {
      return (await db.query(sql, values)).rows
    } finally {
      await db.end()
    }
  }
  // PostgreSQL needs a moment to notice that someone left.
  const alone = async (name) => {
    const sql = 'SELECT 1 FROM pg_stat_activity WHERE datname=$1'
    for (let i = 0; (await admin.query(sql, [name])).rowCount; i++) {
      assert.ok(i < 100, 'Someone is still connected')
      await sleep(50)
    }
  }
  const upgrade = (name) => {
    const run = spawnSync('psql', [address(name)], {
      input: readFileSync(script),
      encoding: 'utf8',
      timeout: 30000,
    })
    assert.equal(run.error, undefined)
    return run.stdout + run.stderr
  }
  const media = join(common.HAMSTER_MEDIA_ROOT, 'Draft')
  const env = (name, port) => ({
    ...common,
    DB_DATABASE: name,
    HAMSTER_RESTORE_URL: '',
    HAMSTER_MIGRATE: 'true',
    TMDB_API_KEY: 'fixture',
    BIND_ADDR: '127.0.0.1:' + port,
  })
  let server
  const stop = async (name) => {
    if (!server) return
    const gone = once(server, 'exit')
    server.kill()
    await gone
    server = null
    if (name) await alone(name)
  }
  /** Runs `act` with a server on this database. */
  const serve = async (name, act) => {
    const port = await freePort()
    server = spawn(binary, [], { env: env(name, port), stdio: 'inherit' })
    const base = `http://127.0.0.1:${port}`
    for (let i = 0; !(await fetch(base + '/health').then((r) => r.ok).catch(() => false)); i++) {
      assert.ok(i < 100 && server.exitCode === null, 'Server did not start')
      await sleep(100)
    }
    let token
    const api = async (path, body, method = body ? 'POST' : 'GET', expected = 200) => {
      const res = await fetch(`${base}/api/v1/${path}`, {
        method,
        headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + token },
        body: body && JSON.stringify(body),
        signal: AbortSignal.timeout(30000),
      })
      const text = await res.text()
      assert.equal(res.status, expected, `${method} ${path}: ${text}`)
      return JSON.parse(text)
    }
    token = (await api('login', { email, password })).token
    const until = async (id, done) => {
      for (let i = 0; ; i++) {
        const check = await api(`${at}/${id}`)
        if (done(check)) return check
        assert.ok(i < 400, `Still ${check.phase}: ${check.error}`)
        await sleep(25)
      }
    }
    await act(api, until)
    await stop(name)
  }
  const linked = async (name) =>
    (
      await ask(name, 'SELECT title FROM movies m JOIN movie_files f ON f.movie_id=m.id ORDER BY 1')
    ).map((row) => row.title)
  /** Every row of the library and the checks, without the columns that may be missing. */
  const rows = async (name) => {
    const all = {}
    for (const table of ['folder_checks', 'folder_check_titles', 'folder_check_files', 'movies', 'movie_files'])
      all[table] = (
        await ask(name, `SELECT to_jsonb(t)-'offline'-'confirmed' AS row FROM ${table} t ORDER BY id`)
      ).map(({ row }) => row)
    return all
  }

  try {
    const source = await copy()
    const init = spawnSync(binary, ['--init', email], {
      env: env(source, 1),
      input: password + '\n',
      encoding: 'utf8',
      timeout: 30000,
    })
    assert.equal(init.status, 0, init.stderr)
    const shelf = async (label, films) => {
      const aged = new Date(Date.now() - 40 * 86_400_000)
      for (const title of films) {
        const file = join(media, label, `${title}/${title}.mkv`)
        await mkdir(dirname(file), { recursive: true })
        await writeFile(file, 'invented ' + title)
        await utimes(file, aged, aged)
      }
      const [{ id }] = await ask(
        source,
        `INSERT INTO root_folders(name,path,media_type,created_at) VALUES($1,$2,'movies',now()) RETURNING id`,
        [label, join(media, label)]
      )
      return id
    }
    const watch = (name, title) =>
      ask(
        name,
        `INSERT INTO user_watched(user_id,kind,item_id) SELECT u.id,'movie',m.id FROM users u,movies m WHERE m.title=$1`,
        [title]
      )
    const past = await shelf('Past', ['Slow Orchard (2020)', 'Iron Lullaby (2011)'])
    const halfway = await shelf('Halfway', [
      'Copper Kite (2015)',
      'Velvet Anchor (2015)',
      'Plain Harvest (2022)',
    ])
    let history, half
    await serve(source, async (api, until) => {
      const add = async (rootId) => {
        const { id } = await api(at, { rootId })
        const { revision } = await until(id, (check) => check.phase === 'review')
        await api(`${at}/${id}/add`, { revision, mounted: true })
        await until(id, (check) => check.phase === 'added')
        return id
      }
      const undo = async (id) => {
        const { revision } = await api(`${at}/${id}/undo`)
        await api(`${at}/${id}/undo`, { revision })
      }
      // An undo that is done and kept one film, and one that stopped after its first film.
      history = await add(past)
      await watch(source, 'Iron Lullaby')
      await undo(history)
      await until(history, (check) => check.phase === 'added' && check.undoneAt)
      half = await add(halfway)
      await watch(source, 'Velvet Anchor')
      await ask(
        source,
        `CREATE FUNCTION stop_halfway() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
           IF EXISTS(SELECT FROM folder_check_files WHERE state='undone' AND check_id='${half}')
           THEN RAISE EXCEPTION 'invented fault'; END IF; RETURN OLD; END $$;
         CREATE TRIGGER stop_halfway BEFORE DELETE ON movie_files FOR EACH ROW EXECUTE FUNCTION stop_halfway()`
      )
      await undo(half)
      await until(half, (check) => check.phase === 'undoing' && check.interrupted)
      await ask(source, 'DROP FUNCTION stop_halfway() CASCADE')
    })
    // Nobody uses the film any more that the summary promised to keep.
    await ask(source, "DELETE FROM user_watched w USING movies m WHERE m.id=w.item_id AND m.title='Velvet Anchor'")
    await alone(source)
    const left = await linked(source)
    assert.equal(left.length, 3)
    assert.ok(left.includes('Velvet Anchor') && left.includes('Iron Lullaby'))
    const confirmedOnly = ['Iron Lullaby', 'Velvet Anchor']

    // Confirmed on this build: it goes on, and takes no more than was confirmed. The script
    // does not mind it.
    const current = await copy(source)
    const whole = await rows(current)
    await alone(current)
    assert.match(upgrade(current), /new confirmation: 0/)
    assert.deepEqual(await rows(current), whole)
    await serve(current, async (api, until) => {
      assert.equal((await api(`${at}/${half}`)).unconfirmed, false)
      await api(`${at}/${half}/continue`, {})
      await until(half, (check) => check.phase === 'added')
    })
    assert.deepEqual(await linked(current), confirmedOnly)

    // The columns are there, but nobody saved a confirmation, or only that of an earlier undo.
    for (const saved of [null, { revision: 'earlier' }]) {
      const unsaved = await copy(source)
      await ask(unsaved, 'UPDATE folder_checks SET confirmed=$2 WHERE id=$1', [half, saved])
      await serve(unsaved, async (api, until) => {
        const check = await api(`${at}/${half}`)
        assert.deepEqual([check.interrupted, check.unconfirmed], [true, true])
        const { revision, files } = await api(`${at}/${half}/undo`)
        assert.equal(files, 2)
        await api(`${at}/${half}/undo`, {}, 'POST', 409)
        await api(`${at}/${half}/undo`, { revision: 'earlier' }, 'POST', 409)
        assert.equal((await api(`${at}/${half}`)).phase, 'undoing')
        if (!saved) {
          await Promise.all([1, 2].map(() => api(`${at}/${half}/continue`, {})))
          await sleep(300)
          const now = await api(`${at}/${half}`)
          assert.deepEqual([now.phase, now.interrupted, now.unconfirmed], ['added', false, false])
          assert.equal(now.files.filter((file) => file.state === 'undone').length, 1)
        }
        assert.deepEqual(await linked(unsaved), left, 'Nothing goes without a confirmation')
        // The summary is still right, so it can be confirmed.
        await api(`${at}/${half}/undo`, { revision })
        await until(half, (now) => now.phase === 'added' && now.undoneAt)
        assert.deepEqual(await linked(unsaved), ['Iron Lullaby'])
      })
    }

    for (const missing of [['confirmed'], ['offline', 'confirmed']]) {
      const draft = await copy(source)
      for (const column of missing) await ask(draft, 'ALTER TABLE folder_checks DROP COLUMN ' + column)
      const before = await rows(draft)
      // Without the script: an explanation everywhere, and no change.
      await serve(draft, async (api) => {
        for (const [path, body] of [
          [at],
          [at, { rootId: past }],
          [`${at}/${half}`],
          [`${at}/${half}/continue`, {}],
          [`${at}/${half}/undo`],
          [`${at}/${half}/undo`, {}],
          [`${at}/${half}/undo`, { revision: 'any' }],
          [`${at}/${history}/undo`, { revision: 'any' }],
        ]) {
          const { error } = await api(path, body, body ? 'POST' : 'GET', 409)
          assert.match(error, /earlier test build.*upgrade-draft-folder-checks\.md/)
        }
        await sleep(300)
        assert.match(upgrade(draft), /Stop Hamster first/)
      })
      assert.deepEqual(await rows(draft), before)
      await alone(draft)
      // With it, only the interrupted undo is different. A second run changes nothing.
      assert.match(upgrade(draft), /COMMIT[\s\S]*new confirmation: 1/)
      const after = await rows(draft)
      assert.deepEqual(after, {
        ...before,
        folder_checks: before.folder_checks.map((check) =>
          check.id === half ? { ...check, phase: 'added', error: null } : check
        ),
      })
      await alone(draft)
      assert.match(upgrade(draft), /new confirmation: 0/)
      assert.deepEqual(await rows(draft), after)
      await serve(draft, async (api, until) => {
        const done = await api(`${at}/${history}`)
        assert.ok(done.undoneAt)
        assert.deepEqual(done.files.map((file) => file.state).sort(), ['added', 'undone'])
        await api(`${at}/${half}/continue`, {})
        await api(`${at}/${half}/undo`, {}, 'POST', 409)
        assert.deepEqual(await linked(draft), left)
        const { revision } = await api(`${at}/${half}/undo`)
        await api(`${at}/${half}/undo`, { revision })
        await until(half, (check) => check.phase === 'added' && check.undoneAt)
        assert.deepEqual(await linked(draft), ['Iron Lullaby'])
      })
    }
  } finally {
    await stop()
    for (const name of names) await admin.query(`DROP DATABASE ${name} WITH (FORCE)`)
    await rm(media, { recursive: true, force: true })
  }
  console.log('Passed upgrading draft databases, and no undo without a saved confirmation')
}
