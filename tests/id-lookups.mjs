// A folder check asks TMDB for the IMDb ID of each film. That is optional, so it stops after
// three failures in a row, and everything else goes on. Called by fresh.mjs, with TMDB served
// by requests.mjs.
import assert from 'node:assert/strict'
import { mkdir, rm, utimes, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { confirmUndo } from './undo-preview.mjs'
import { breakLookup, byId, lookupTitles } from './bulk-import.mjs'

const films = lookupTitles.map((title, n) => ({
  id: String(910021 + n),
  title,
  path: `${title} (${1961 + n})/${title}.${1961 + n}.mkv`,
}))

export async function checkIdLookups(api, db, env) {
  const folder = join(env.HAMSTER_MEDIA_ROOT, 'Reel shelf')
  const aged = new Date(Date.now() - 40 * 86_400_000)
  const place = async (some) => {
    for (const { path } of some) {
      const file = join(folder, path)
      await mkdir(dirname(file), { recursive: true })
      await writeFile(file, 'invented ' + path)
      await utimes(file, aged, aged)
    }
  }
  // The first four come later.
  const [late, early] = [films.slice(0, 4), films.slice(4)]
  await place(early)
  const { rows: roots } = await db.query(
    `INSERT INTO root_folders(name,path,media_type,created_at) VALUES('Reel shelf',$1,'movies',now()) RETURNING id`,
    [folder]
  )
  const root = roots[0].id
  await db.query(
    `INSERT INTO app_settings(key,value,created_at) VALUES('tmdbApiKey','"fixture"',now())`
  )
  let searched = []
  /** What TMDB sends instead of an answer. Every search is noted. */
  const answers = (instead) =>
    breakLookup((kind, what) => {
      if (kind === 'search') searched.push(what)
      return instead(kind, what)
    })
  const reset = () => ((byId.length = 0), (searched = []))
  const settle = async (id, phase) => {
    for (let i = 0; ; i++) {
      const check = await api('imports/folders/' + id)
      if (check.phase === phase) return check
      assert.ok(!check.interrupted && i < 600, `Still ${check.phase}: ${check.error}`)
      await sleep(50)
    }
  }
  const start = async () => (await api('imports/folders', { rootId: root })).id
  const check = async () => {
    reset()
    return settle(await start(), 'review')
  }
  // The films of a review that have an ID.
  const named = async ({ id }) =>
    (
      await db.query(
        `SELECT name,coalesce(choice,options->0)->>'imdbId' AS imdb FROM folder_check_titles WHERE check_id=$1 ORDER BY name`,
        [id]
      )
    ).rows
      .filter((row) => row.imdb)
      .map((row) => {
        assert.equal(row.imdb, 'tt' + films.find((film) => film.title === row.name).id)
        return row.name
      })
  const titles = (some) => some.map((film) => film.title)
  const matched = (found, some) =>
    assert.deepEqual(
      found.titles.map((title) => [title.name, title.state]).sort(),
      titles(some).map((title) => [title, 'clear'])
    )
  const ok = () => undefined
  const failing = (kind) => kind === 'id' && { status: 500 }

  try {
    // No answer at all, then an error. Up to four lookups run at once.
    for (const bad of [{ hang: true }, { status: 500 }]) {
      answers((kind) => kind === 'id' && bad)
      const at = Date.now()
      const found = await check()
      assert.ok(Date.now() - at < 12_000, 'One round of waiting, not three')
      assert.ok([3, 4].includes(byId.length), `${byId.length} lookups before the stop`)
      assert.deepEqual([...searched].sort(), titles(early), 'Searches go on')
      matched(found, early)
      assert.deepEqual(await named(found), [])

      // The same check stays without them, also for a choice by hand. A new one tries again.
      answers(ok)
      reset()
      const [title] = found.titles
      await api(
        `imports/folders/${found.id}/titles/${title.id}`,
        { title: title.options[0] },
        'PATCH'
      )
      assert.deepEqual(byId, [])
      const fresh = await check()
      assert.equal(byId.length, early.length)
      assert.deepEqual(await named(fresh), titles(early))
    }

    // An answer in between starts the count again, and so does one without an ID.
    let n = 0
    answers((kind) => kind === 'id' && n++ % 2 === 0 && { status: 500 })
    let found = await check()
    assert.equal(byId.length, early.length)
    assert.equal((await named(found)).length, early.length / 2)
    answers((kind, id) => kind === 'id' && { body: { id: Number(id), title: 'x', imdb_id: null } })
    found = await check()
    assert.equal(byId.length, early.length, 'No ID is an answer')
    assert.deepEqual(await named(found), [])
    matched(found, early)

    // All of TMDB goes away. Continue tries the rest again, and the IDs that are missing.
    let searches = 0
    answers((kind) => (kind === 'id' || ++searches > 4) && { status: 500 })
    found = await check()
    const open = found.titles.filter((title) => title.state === 'waiting').length
    assert.equal(open, early.length - 4)
    answers(ok)
    reset()
    await api(`imports/folders/${found.id}/continue`, {})
    found = await settle(found.id, 'review')
    matched(found, early)
    assert.equal(byId.length, early.length)
    assert.deepEqual(await named(found), titles(early))

    // Discarding works while a lookup hangs, and the next check is not affected.
    answers((kind) => kind === 'id' && { hang: true })
    reset()
    const dropped = await start()
    for (let i = 0; !byId.length; i++) {
      assert.ok(i < 200, 'No lookup')
      await sleep(25)
    }
    await api('imports/folders/' + dropped, undefined, 'DELETE')
    answers(ok)
    found = await check()
    assert.deepEqual(await named(found), titles(early))

    // Saved IDs are used without a lookup, also after the stop.
    await api(`imports/folders/${found.id}/add`, { revision: found.revision, mounted: true })
    await settle(found.id, 'added')
    await confirmUndo(api, found.id)
    await sleep(50)
    await settle(found.id, 'added')
    await place(late)
    answers(failing)
    found = await check()
    assert.deepEqual(
      [...new Set(byId)].filter((id) => !late.some((film) => film.id === id)),
      []
    )
    assert.ok([3, 4].includes(byId.length))
    matched(found, films)
    assert.deepEqual(await named(found), titles(early))
  } finally {
    breakLookup('')
    await db.query('DELETE FROM folder_checks WHERE root_folder_id=$1', [root])
    await db.query('DELETE FROM movies WHERE root_folder_id=$1', [root])
    await db.query('DELETE FROM root_folders WHERE id=$1', [root])
    await db.query("DELETE FROM app_settings WHERE key='tmdbApiKey'")
    await rm(folder, { recursive: true, force: true })
  }
  console.log('Passed stopping optional ID lookups of a folder check')
}
