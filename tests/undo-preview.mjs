// Undo never goes beyond the summary that was confirmed. Two administrators work on the same
// addition: one reads the summary while the other continues it. Called by fresh.mjs, with TMDB
// served by requests.mjs.
import assert from 'node:assert/strict'
import { mkdir, rm, utimes, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

/** Undo as the page does it: read the summary, then confirm exactly that. */
export async function confirmUndo(api, id, times = 1) {
  const at = `imports/folders/${id}/undo`
  const { revision } = await api(at)
  await Promise.all(Array.from({ length: times }, () => api(at, { revision })))
}

const film = (id, title, year) => ({ id, title, path: `${title} (${year})/${title}.${year}.mkv` })
const kite = film('910017', 'Copper Kite', 2015)
const anchor = film('910016', 'Velvet Anchor', 2015)
// Requested before the folder came. It is always the last one to be added.
const harvest = film('910013', 'Plain Harvest', 2022)
const all = [kite, anchor, harvest]
const paths = (films) => films.map((one) => one.path).sort()

export async function checkUndoPreview(api, db, env, password) {
  const folder = join(env.HAMSTER_MEDIA_ROOT, 'Two admins shelf')
  const aged = new Date(Date.now() - 40 * 86_400_000)
  for (const { path } of all) {
    const file = join(folder, path)
    await mkdir(dirname(file), { recursive: true })
    await writeFile(file, 'invented ' + path)
    await utimes(file, aged, aged)
  }
  const ids = all.map((one) => one.id)
  const rows = async (sql, values) => (await db.query(sql, values)).rows
  await db.query('DELETE FROM movies WHERE tmdb_id=ANY($1)', [ids])
  const [{ id: root }] = await rows(
    `INSERT INTO root_folders(name,path,media_type,created_at) VALUES('Two admins shelf',$1,'movies',now()) RETURNING id`,
    [folder]
  )
  await db.query(
    `INSERT INTO movies(title,year,tmdb_id,requested,has_file,root_folder_id,created_at)
     VALUES('Plain Harvest',2022,$1,true,false,$2,now())`,
    [harvest.id, root]
  )
  await db.query(
    `INSERT INTO app_settings(key,value,created_at) VALUES('tmdbApiKey','"fixture"',now()) ON CONFLICT(key) DO NOTHING`
  )
  const email = 'second-admin@example.test'
  await api('users', { email, password, isAdmin: true }, 'POST', 201)
  const { token } = await api('login', { email, password })
  const second = (path, body, method = body ? 'POST' : 'GET', expected = 200) =>
    api(path, body, method, expected, token)
  const [{ id: person }] = await rows('SELECT id FROM users WHERE email=$1', [email])

  const at = 'imports/folders'
  const until = async (id, done) => {
    for (let i = 0; ; i++) {
      const check = await api(`${at}/${id}`)
      if (done(check)) return check
      assert.ok(i < 400, `Still ${check.phase}: ${check.error}`)
      await sleep(25)
    }
  }
  const settle = (id) => until(id, (check) => check.phase === 'added')
  const goOn = async (id) => {
    await second(`${at}/${id}/continue`, {})
    return settle(id)
  }
  const preview = (id) => api(`${at}/${id}/undo`)
  const confirm = (id, revision, expected = 200, as = api) =>
    as(`${at}/${id}/undo`, revision ? { revision } : {}, 'POST', expected)
  const linked = async () =>
    (
      await rows(
        'SELECT relative_path AS path FROM movie_files f JOIN movies m ON m.id=f.movie_id WHERE m.root_folder_id=$1',
        [root]
      )
    )
      .map((row) => row.path)
      .sort()
  const wanted = async () =>
    (await rows('SELECT title FROM movies WHERE root_folder_id=$1 AND requested', [root])).map(
      (row) => row.title
    )
  const use = (films) =>
    db.query(
      `INSERT INTO user_watched(user_id,kind,item_id) SELECT $1,'movie',id FROM movies WHERE tmdb_id=ANY($2)`,
      [person, films.map((one) => one.id)]
    )
  const forget = () => db.query('DELETE FROM user_watched WHERE user_id=$1', [person])
  const before = async () => {
    assert.deepEqual([await linked(), await wanted()], [[], ['Plain Harvest']])
  }
  const reset = async (id) => {
    await forget()
    await confirmUndo(api, id)
    await settle(id)
    await before()
  }

  await db.query(`CREATE FUNCTION break_addition() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    RAISE EXCEPTION 'invented fault'; END $$`)
  await db.query(`CREATE FUNCTION hold_addition() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    PERFORM pg_advisory_xact_lock(4245); RETURN NEW; END $$`)
  const on = (what, path) =>
    db.query(
      `CREATE TRIGGER fault BEFORE INSERT ON movie_files FOR EACH ROW
       WHEN (NEW.relative_path LIKE '${path}') EXECUTE FUNCTION ${what}_addition()`
    )
  const off = () => db.query('DROP TRIGGER fault ON movie_files')
  /** An addition that really stopped, before the requested film or before any. */
  const paused = async (path = harvest.path) => {
    for (let i = 0; ; i++) {
      const { id } = await api(at, { rootId: root })
      const check = await until(id, (now) => now.phase === 'review')
      // Titles are added in the order of their random IDs.
      const owner = check.files.find((file) => file.path === harvest.path).titleId
      if (check.titles.some((title) => title.id > owner)) {
        assert.ok(i < 100)
        continue
      }
      await on('break', path)
      await api(`${at}/${id}/add`, { revision: check.revision, mounted: true })
      const stopped = await until(id, (now) => now.interrupted)
      await off()
      const added = path === harvest.path ? 2 : 0
      assert.deepEqual([stopped.progress.added, stopped.progress.queued], [added, 3 - added])
      return id
    }
  }

  try {
    await before()
    // One administrator reads the summary, the other lets the addition finish.
    let id = await paused()
    await use([anchor])
    const old = await preview(id)
    assert.deepEqual(
      [old.files, old.remove, old.restore, old.wanted, old.waiting, old.paused, old.running],
      [1, 1, 0, 0, 1, true, false]
    )
    assert.deepEqual(old.stays.map((title) => title.title), ['Velvet Anchor'])
    assert.equal((await preview(id)).revision, old.revision, 'Looking again is the same summary')
    await goOn(id)
    await confirm(id, old.revision, 409)
    await confirm(id, null, 409)
    await sleep(100)
    assert.equal((await api(`${at}/${id}`)).phase, 'added')
    assert.deepEqual([await linked(), await wanted()], [paths(all), []])
    // The new summary says that a request opens again. Both confirm it, and it counts once.
    const now = await preview(id)
    assert.deepEqual(
      [now.files, now.remove, now.restore, now.wanted, now.waiting, now.paused],
      [2, 1, 1, 1, 0, false]
    )
    await Promise.all([confirm(id, now.revision), confirm(id, now.revision, 200, second)])
    await settle(id)
    assert.deepEqual([await linked(), await wanted()], [paths([anchor]), ['Plain Harvest']])
    // Sent again after a lost answer, it is still the same undo. An older one is refused.
    await forget()
    await confirm(id, now.revision)
    await confirm(id, old.revision, 409)
    await sleep(100)
    assert.deepEqual(await linked(), paths([anchor]), 'A retry must not undo what stayed')
    // A restart in the middle of the undo. What was to stay stays, although nobody uses it now.
    await db.query("UPDATE folder_checks SET phase='undoing' WHERE id=$1", [id])
    assert.equal((await api(`${at}/${id}`)).interrupted, true)
    await goOn(id)
    assert.deepEqual(await linked(), paths([anchor]), 'A continued undo must not go further')
    await reset(id)

    // The other one continues at this moment.
    id = await paused()
    const during = await preview(id)
    await on('hold', harvest.path)
    await db.query('SELECT pg_advisory_lock(4245)')
    try {
      await second(`${at}/${id}/continue`, {})
      await confirm(id, during.revision, 409)
      assert.equal((await preview(id)).running, true)
      assert.deepEqual(await linked(), paths([kite, anchor]))
    } finally {
      await db.query('SELECT pg_advisory_unlock(4245)')
    }
    await settle(id)
    await off()
    await confirm(id, during.revision, 409)
    assert.deepEqual(await linked(), paths(all))
    await reset(id)

    // Everything added is in use, so the summary only stops the rest. That must not undo it later.
    id = await paused()
    await use([kite, anchor])
    let stop = await preview(id)
    assert.deepEqual([stop.files, stop.stays.length, stop.waiting], [0, 2, 1])
    await goOn(id)
    await confirm(id, stop.revision, 409)
    assert.deepEqual([await linked(), await wanted()], [paths(all), []])
    await reset(id)
    id = await paused()
    await use([kite, anchor])
    stop = await preview(id)
    await confirm(id, stop.revision)
    await settle(id)
    await confirm(id, stop.revision)
    assert.deepEqual([await linked(), await wanted()], [paths([kite, anchor]), ['Plain Harvest']])
    await reset(id)

    // Someone starts to use a title, or stops, after the summary was read.
    id = await paused()
    const free = await preview(id)
    await use([kite])
    await confirm(id, free.revision, 409)
    const held = await preview(id)
    assert.deepEqual([held.files, held.stays.length], [1, 1])
    await forget()
    await confirm(id, held.revision, 409)
    assert.deepEqual(await linked(), paths([kite, anchor]))
    await reset(id)

    // Cancelling needs no summary as long as nothing was added.
    id = await paused('%')
    await goOn(id)
    await confirm(id, null, 409)
    assert.deepEqual(await linked(), paths(all))
    await reset(id)
    id = await paused('%')
    await confirm(id, null)
    await settle(id)
    await before()

    // Both at the same moment, as often as it takes to see either one win.
    const won = { undo: 0, addition: 0 }
    for (let round = 0; round < 8; round++) {
      id = await paused()
      const { revision } = await preview(id)
      const later = (ms, act) => sleep(ms).then(act)
      const [refused] = await Promise.all([
        later(round % 2, () =>
          confirm(id, revision).then(
            () => false,
            (error) => assert.match(error.message, /returned 409/) ?? true
          )
        ),
        later(round % 2 ? 0 : 1, () => second(`${at}/${id}/continue`, {})),
      ])
      await settle(id)
      assert.deepEqual(await linked(), refused ? paths(all) : [])
      won[refused ? 'addition' : 'undo']++
      if (refused) await reset(id)
      else await before()
    }
    console.log('Undo and a continued addition at the same moment:', won)
  } finally {
    await db.query('DROP FUNCTION IF EXISTS break_addition(), hold_addition() CASCADE')
    await forget()
    await db.query('DELETE FROM movies WHERE root_folder_id=$1', [root])
    await db.query('DELETE FROM root_folders WHERE id=$1', [root])
    await db.query('DELETE FROM users WHERE id=$1', [person])
    await db.query("DELETE FROM app_settings WHERE key='tmdbApiKey'")
    await rm(folder, { recursive: true })
  }
  console.log('Passed undoing only what was confirmed, with two administrators')
}
