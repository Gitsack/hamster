// One folder check through everything that can interrupt it: a restart, a missing entry at its
// position and storage that is really away. Then imports into other folders right after a
// refusal. Called by fresh.mjs. Swapping folders stands in for the mount.
import assert from 'node:assert/strict'
import { mkdir, rename, rm, utimes, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

const STEP = 2000

export async function checkFolderRecovery(api, db, env, restart) {
  const folder = join(env.HAMSTER_MEDIA_ROOT, 'Relay shelf')
  const other = join(env.HAMSTER_MEDIA_ROOT, 'Second shelf')
  const away = folder + ' away'
  const aged = new Date(Date.now() - 40 * 86_400_000)
  const film = (n) => `Relay ${1000 + n} (2015).mkv`
  const place = async (path) => {
    await writeFile(path, 'invented ' + path)
    await utimes(path, aged, aged)
  }
  const paths = Array.from({ length: STEP + 40 }, (_, n) => film(n))
  await mkdir(folder)
  await mkdir(other)
  for (let i = 0; i < paths.length; i += 200)
    await Promise.all(paths.slice(i, i + 200).map((path) => place(join(folder, path))))
  await place(join(other, 'Second One (2016).mkv'))
  const one = async (sql, values) => (await db.query(sql, values)).rows[0]
  const added = async (name, path) =>
    (
      await one(
        `INSERT INTO root_folders(name,path,media_type,created_at) VALUES($1,$2,'movies',now()) RETURNING id`,
        [name, path]
      )
    ).id
  const [root, second] = [await added('Relay shelf', folder), await added('Second shelf', other)]
  const movie = async (title, year, rootId) =>
    (
      await one(
        `INSERT INTO movies(title,year,requested,monitored,has_file,root_folder_id,created_at)
         VALUES($1,$2,true,false,false,$3,now()) RETURNING id`,
        [title, year, rootId]
      )
    ).id
  const at = 'imports/folders'
  const show = (id) => api(`${at}/${id}`)
  const start = async (rootId = root) => (await api(at, { rootId })).id
  const until = async (id, done) => {
    for (let i = 0; ; i++) {
      const check = await show(id)
      if (done(check)) return check
      assert.ok(i < 600, `Still ${check.phase}: ${check.error}`)
      await sleep(50)
    }
  }
  const phase = (id, name) =>
    until(id, (check) => {
      assert.ok(!check.interrupted, check.error)
      return check.phase === name
    })
  const go = async (id) => {
    await api(`${at}/${id}/continue`, {})
    return until(id, (check) => check.interrupted)
  }
  const disconnect = async () => {
    await rename(folder, away)
    await mkdir(folder)
    // Before and after the position, and one with the name of a file that was found.
    // Names of registered files would pass for the library, see the README.
    for (const path of ['Aardvark (2015).mkv', film(5), 'Zebra (2015).mkv'])
      await writeFile(join(folder, path), 'stray')
  }
  const reconnect = async () => {
    await rm(folder, { recursive: true })
    await rename(away, folder)
  }
  /** The storage is there and only the position is gone. */
  const incomplete = (check, entry, files = STEP) => {
    assert.deepEqual([check.phase, check.offline, check.interrupted], ['scanning', false, true])
    assert.ok(check.error.includes(`“${entry}”, which can no longer be found`), check.error)
    assert.match(check.error, /The rest of the folder was not checked/)
    assert.doesNotMatch(check.error, /storage|mount|disconnect/i)
    assert.equal(check.progress.files, files, 'What was found is kept')
  }
  const offline = (check, files = STEP) => {
    assert.deepEqual([check.phase, check.offline], ['scanning', true])
    assert.match(check.error, /not mounted/)
    assert.equal(check.progress.files, files, 'No stray file joins the check')
  }
  const found = (check) => check.files.map((file) => file.path).sort()
  const files = async (rootId) =>
    (
      await db.query(
        `SELECT f.relative_path AS path FROM movie_files f JOIN movies m ON m.id=f.movie_id
         WHERE m.root_folder_id=$1 ORDER BY 1`,
        [rootId]
      )
    ).rows.map((row) => row.path)
  const jobs = { HAMSTER_JOBS: env.HAMSTER_JOBS, HAMSTER_AUTO_IMPORT: env.HAMSTER_AUTO_IMPORT }

  try {
    // The server is stopped in the second step, after the first was saved.
    await db.query(`CREATE FUNCTION wait_for_restart() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
      PERFORM pg_advisory_xact_lock(4244); RETURN NEW; END $$`)
    await db.query(
      `CREATE TRIGGER wait_for_restart BEFORE INSERT ON folder_check_files FOR EACH ROW
       WHEN (NEW.relative_path='${film(STEP)}') EXECUTE FUNCTION wait_for_restart()`
    )
    await db.query('SELECT pg_advisory_lock(4244)')
    let id = await start()
    for (let i = 0; ; i++) {
      const { n } = await one(
        "SELECT count(*)::int AS n FROM pg_locks WHERE locktype='advisory' AND NOT granted"
      )
      if (n) break
      assert.ok(i < 600, 'The check did not get to its second step')
      await sleep(50)
    }
    await restart()
    await db.query('SELECT pg_advisory_unlock(4244)')
    await db.query('DROP FUNCTION wait_for_restart CASCADE')
    let check = await show(id)
    assert.deepEqual([check.interrupted, check.offline, check.error], [true, false, null])
    const position = film(STEP - 1)
    assert.deepEqual([check.position, check.progress.files], [position, STEP])

    // The entry it stopped at is gone. The storage is there, and nobody says otherwise, also
    // when it is tried again and after another restart.
    const aside = join(env.HAMSTER_MEDIA_ROOT, 'aside.mkv')
    await rename(join(folder, position), aside)
    for (let i = 0; i < 2; i++) incomplete(await go(id), position)
    await restart()
    incomplete(await show(id), position)

    // Now the storage is really away, with other files in its place. A new check of this folder
    // could not tell, as none of its files is registered, but this one can.
    await disconnect()
    for (let i = 0; i < 2; i++) offline(await go(id))
    await restart()
    offline(await show(id))
    await reconnect()
    incomplete(await go(id), position)

    // The entry is back: the check goes on with exactly the files that were left.
    await rename(aside, join(folder, position))
    await api(`${at}/${id}/continue`, {})
    check = await phase(id, 'review')
    assert.deepEqual(found(check), paths)

    // Renamed for good. A new check from the start replaces the incomplete one and is complete.
    await db.query("UPDATE folder_checks SET phase='scanning',position=$2 WHERE id=$1", [
      id,
      position,
    ])
    const renamed = 'Relay 9999 (2015).mkv'
    await rename(join(folder, position), join(folder, renamed))
    incomplete(await go(id), position, paths.length)
    const stale = id
    await movie('Relay 1000', 2015, root)
    id = await start()
    await api(`${at}/${stale}`, undefined, 'GET', 404)
    check = await phase(id, 'review')
    assert.deepEqual(found(check), [...paths.filter((path) => path !== position), renamed].sort())
    assert.equal(check.totals.selected, 1)

    // An addition is refused while the storage is away. The next one, into another folder, is
    // not held up, and the same one goes through once the storage is back.
    await movie('Second One', 2016, second)
    let next = await phase(await start(second), 'review')
    await disconnect()
    const add = (review, expected) =>
      api(`${at}/${review.id}/add`, { revision: review.revision, mounted: true }, 'POST', expected)
    await add(check, 503)
    await add(next)
    await phase(next.id, 'added')
    assert.deepEqual(await files(second), ['Second One (2016).mkv'])
    await add(check, 503)
    assert.deepEqual(await files(root), [])
    await reconnect()
    await add(check)
    await phase(id, 'added')
    assert.deepEqual(await files(root), [film(0)])

    // The same for finished downloads, one right after the other. This folder has a registered
    // file by now, so that is what tells its storage from the mount point.
    const downloads = []
    for (const [title, rootId, key] of [
      ['Refused Relay', root, '00000000-0000-4000-8000-000000000001'],
      ['Second Two', second, '00000000-0000-4000-8000-000000000002'],
    ]) {
      const source = join(env.HAMSTER_DOWNLOAD_ROOT, title + ' 2016.mkv')
      await place(source)
      downloads.push(key)
      await db.query(
        `INSERT INTO downloads(id,movie_id,media_type,title,status,progress,remaining_bytes,output_path,created_at,completed_at)
         VALUES($1,$2,'movies',$3,'importing',100,0,$4,now(),now()-interval '2 minutes')`,
        [key, await movie(title, 2016, rootId), title, source]
      )
    }
    const status = async () =>
      (
        await db.query('SELECT status FROM downloads WHERE id=ANY($1) ORDER BY id', [downloads])
      ).rows.map((row) => row.status)
    const settled = async (expected) => {
      for (let i = 0; (await status()).join() !== expected.join(); i++) {
        assert.ok(i < 200, `Downloads are ${await status()} instead of ${expected}`)
        await sleep(50)
      }
    }
    await disconnect()
    Object.assign(env, { HAMSTER_JOBS: 'true', HAMSTER_AUTO_IMPORT: 'true' })
    // The worker starts with the server and takes both in one pass, the refused one first.
    await restart()
    await settled(['importing', 'completed'])
    // A check that starts now is refused as well, and says so.
    await api(at, { rootId: root }, 'POST', 503)
    next = await phase(await start(second), 'review')
    assert.equal(next.registered, 2)
    assert.deepEqual(await files(root), [film(0)])
    await reconnect()
    await restart()
    await settled(['completed', 'completed'])
    assert.equal((await files(root)).length, 2)
  } finally {
    Object.assign(env, jobs)
    for (const [name, value] of Object.entries(jobs)) if (value === undefined) delete env[name]
    const roots = [[root, second]]
    await db.query('DROP FUNCTION IF EXISTS wait_for_restart CASCADE')
    await db.query('DELETE FROM folder_checks WHERE root_folder_id=ANY($1)', roots)
    await db.query(
      'DELETE FROM downloads WHERE movie_id IN (SELECT id FROM movies WHERE root_folder_id=ANY($1))',
      roots
    )
    await db.query('DELETE FROM movies WHERE root_folder_id=ANY($1)', roots)
    await db.query('DELETE FROM root_folders WHERE id=ANY($1)', roots)
    for (const path of [folder, away, other]) await rm(path, { recursive: true, force: true })
    await restart()
  }
  console.log('Passed a folder check through restarts, a lost position and lost storage')
}
