// A list requested a film under another title first, and a later folder check cannot get IMDb
// IDs. The file is neither added a second time nor matched by guessing: checking again settles
// it, or an administrator does. No request is cancelled. Called by fresh.mjs, with TMDB served
// by requests.mjs.
import assert from 'node:assert/strict'
import { mkdir, readdir, rm, utimes, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { confirmUndo } from './undo-preview.mjs'
import { breakLookup, byId } from './bulk-import.mjs'

const comet = 'Paper Comet (2018)/Paper.Comet.2018.1080p.mkv'
// The same film, in a folder that gives it another name.
const second = 'More/Paper Comet 2018 480p.mkv'
const lantern = 'Low Lantern (2018)/Low.Lantern.2018.mkv'
const blank = 'Blank Reel (2018)/Blank.Reel.2018.mkv'
const ferry = 'Far Ferry (1990)/Far.Ferry.1990.mkv'

export async function checkMaybeListed(api, db, env) {
  const folder = join(env.HAMSTER_MEDIA_ROOT, 'Doubt shelf')
  const aged = new Date(Date.now() - 40 * 86_400_000)
  const place = async (...paths) => {
    await rm(folder, { recursive: true, force: true })
    for (const path of paths) {
      const file = join(folder, path)
      await mkdir(dirname(file), { recursive: true })
      await writeFile(file, 'invented ' + path)
      await utimes(file, aged, aged)
    }
  }
  await place(comet)
  const {
    rows: [{ id: root }],
  } = await db.query(
    `INSERT INTO root_folders(name,path,media_type,created_at) VALUES('Doubt shelf',$1,'movies',now()) RETURNING id`,
    [folder]
  )
  const setKey = () =>
    db.query(
      `INSERT INTO app_settings(key,value,created_at) VALUES('tmdbApiKey','"fixture"',now()) ON CONFLICT(key) DO NOTHING`
    )
  const { id: list } = await api(
    'import-lists',
    {
      name: 'Doubt list',
      type: 'imdb_list',
      mediaType: 'movies',
      settings: { imdbListId: 'ls4321' },
      rootFolderId: root,
      autoAdd: true,
      enabled: true,
    },
    'POST',
    201
  )
  const csv =
    'Const,Title,Title Type,Year\ntt910014,Papierkomet,Movie,2018\ntt919999,Tin Harbor,Movie,2018'
  const sync = () => api(`import-lists/${list}/sync`, { csv })
  const settle = async (id, phase) => {
    for (let i = 0; ; i++) {
      const check = await api('imports/folders/' + id)
      if (check.phase === phase) return check
      assert.ok(!check.interrupted && i < 600, `Still ${check.phase}: ${check.error}`)
      await sleep(50)
    }
  }
  const check = async () => settle((await api('imports/folders', { rootId: root })).id, 'review')
  const again = async ({ id }) => {
    await api(`imports/folders/${id}/continue`, {})
    return settle(id, 'review')
  }
  const add = async (found) => {
    const { revision } = await api('imports/folders/' + found.id)
    await api(`imports/folders/${found.id}/add`, { revision, mounted: true })
    return settle(found.id, 'added')
  }
  const undo = async ({ id }) => {
    await confirmUndo(api, id)
    await sleep(50)
    return settle(id, 'added')
  }
  const title = (found, name) => found.titles.find((row) => row.name === name)
  const file = (found, path) => found.files.find((row) => row.path === path)
  const states = (found) =>
    Object.fromEntries(found.files.map((row) => [row.path, row.selected ? 'add' : row.reason]))
  const say = async (found, name, body, expected) => {
    await api(
      `imports/folders/${found.id}/titles/${title(found, name).id}`,
      body,
      'PATCH',
      expected
    )
    return api('imports/folders/' + found.id)
  }
  const select = async (found, paths, selected = true) => {
    const ids = paths.map((path) => file(found, path).id)
    await api(`imports/folders/${found.id}/files`, { ids, selected }, 'PATCH')
    return api('imports/folders/' + found.id)
  }
  const listed = (found, name) => found.listed.find((row) => row.title === name)
  const library = async () =>
    Object.fromEntries(
      (
        await db.query(
          'SELECT title,requested,has_file FROM movies WHERE root_folder_id=$1 ORDER BY title',
          [root]
        )
      ).rows.map((row) => [
        row.title,
        [row.requested && 'wanted', row.has_file && 'file'].filter(Boolean).join(' '),
      ])
    )
  const wanted = { Papierkomet: 'wanted', 'Tin Harbor': 'wanted' }
  const reset = async () => {
    await db.query('DELETE FROM folder_checks WHERE root_folder_id=$1', [root])
    await db.query('DELETE FROM movies WHERE root_folder_id=$1', [root])
    assert.equal((await sync()).itemsAdded, 2)
    byId.length = 0
  }

  try {
    await setKey()

    // Two files for one film, an unrelated film of that year, one without an ID and an old one.
    await place(comet, second, lantern, blank, ferry)
    await reset()
    breakLookup('ids')
    let found = await check()
    const open = {
      [comet]: 'maybe_listed_duplicate',
      [second]: 'maybe_listed_duplicate',
      [lantern]: 'maybe_listed',
      [blank]: 'maybe_listed',
      [ferry]: 'add',
    }
    assert.deepEqual(states(found), open)
    assert.deepEqual(
      found.listed.map((row) => [row.title, row.requested]),
      [
        ['Papierkomet', true],
        ['Tin Harbor', true],
      ]
    )
    assert.equal(title(found, 'Low Lantern').near, 2)
    assert.equal(title(found, 'Low Lantern').lookAgain, true)
    // Selecting everything answers nothing.
    found = await select(found, Object.keys(open))
    assert.deepEqual(states(found), open)

    // Still no answer: nothing changes, and it ends after a few lookups.
    byId.length = 0
    found = await again(found)
    assert.deepEqual(states(found), open)
    assert.ok(byId.length <= 4, `${byId.length} lookups`)

    // An answer by hand stays when the IDs arrive, and so does the choice between two files.
    found = await select(found, [lantern])
    found = await select(found, [second])
    assert.equal(found.totals.newMovies, 3, 'New films for now')
    breakLookup('')
    byId.length = 0
    found = await again(found)
    assert.equal(byId.length, new Set(byId).size, 'One lookup for each film')
    assert.deepEqual(states(found), {
      [comet]: 'duplicate',
      [second]: 'add',
      [lantern]: 'add',
      // TMDB answers, but does not know the ID.
      [blank]: 'maybe_listed',
      [ferry]: 'add',
    })
    assert.equal(title(found, 'Paper Comet').libraryTitle, 'Papierkomet')
    assert.equal(title(found, 'Blank Reel').lookAgain, false)
    byId.length = 0
    found = await again(found)
    assert.deepEqual(byId, [], 'What TMDB answered is not asked again')
    assert.deepEqual(await library(), wanted, 'Nothing was added or cancelled yet')

    let done = await add(found)
    const mine = { 'Low Lantern': 'file', 'Far Ferry': 'file' }
    assert.deepEqual(await library(), { ...mine, Papierkomet: 'file', 'Tin Harbor': 'wanted' })
    await undo(done)
    assert.deepEqual(await library(), wanted, 'Undo gives the request back')

    // During the outage an administrator matches by hand. It covers both files, not just one.
    await reset()
    breakLookup('ids')
    // The IDs saved by the addition above would answer already.
    found = await check()
    const komet = listed(found, 'Papierkomet').id
    const other = listed(found, 'Tin Harbor').id
    await say(found, 'Far Ferry', { sameAs: komet }, 409)
    found = await say(found, 'Paper Comet', { sameAs: komet })
    assert.deepEqual([states(found)[comet], states(found)[second]], ['duplicate', 'duplicate'])
    found = await say(found, 'Paper Comet', { unsure: true })
    assert.deepEqual(states(found), open, 'Taken back')
    found = await say(found, 'Paper Comet', { sameAs: komet })
    found = await select(found, [comet])
    // The entry turns out to be another film before the files are added. The answer goes with it.
    const { revision } = found
    await db.query(`UPDATE movies SET tmdb_id='1' WHERE id=$1`, [komet])
    found = await api('imports/folders/' + found.id)
    assert.equal(file(found, comet).selected, false)
    assert.equal(title(found, 'Paper Comet').choice.imdbId, undefined)
    await api(`imports/folders/${found.id}/add`, { revision, mounted: true }, 'POST', 409)
    await db.query(`UPDATE movies SET tmdb_id=NULL WHERE id=$1`, [komet])

    // One right answer and one wrong. The other question stays open, and so does its request.
    found = await say(found, 'Low Lantern', { sameAs: other })
    assert.equal(states(found)[lantern], 'add')
    assert.equal(found.totals.requested, 2)
    done = await add(found)
    assert.deepEqual(await library(), {
      'Far Ferry': 'file',
      Papierkomet: 'file',
      'Tin Harbor': 'file',
    })
    await undo(done)
    assert.deepEqual(await library(), wanted)

    // Once TMDB is back, the wrong answer has left no trace.
    breakLookup('')
    found = await check()
    assert.equal(title(found, 'Low Lantern').libraryId, null)
    assert.equal(title(found, 'Low Lantern').near, 0)
    assert.equal(title(found, 'Paper Comet').libraryTitle, 'Papierkomet')
    assert.equal(states(found)[lantern], 'add')

    // Left open, nothing is added twice, but the request is still there.
    await reset()
    breakLookup('ids')
    done = await add(await check())
    assert.deepEqual(await library(), { 'Far Ferry': 'file', ...wanted })
    await undo(done)
    assert.deepEqual(await library(), wanted)

    // Without a TMDB key matching stays as it was: by title and year, with no such question.
    breakLookup('')
    await reset()
    await db.query("DELETE FROM app_settings WHERE key='tmdbApiKey'")
    await db.query(
      `INSERT INTO movies(title,year,kind,requested,root_folder_id,created_at) VALUES('Low Lantern',2018,'movie',true,$1,now())`,
      [root]
    )
    found = await check()
    assert.deepEqual(states(found), {
      [comet]: 'no_key',
      [second]: 'no_key',
      [lantern]: 'add',
      [blank]: 'no_key',
      [ferry]: 'no_key',
    })
    assert.deepEqual(found.listed, [])
    found = await again(found)
    assert.equal(states(found)[comet], 'no_key')
    assert.deepEqual(byId, [], 'Nothing is looked up')
    assert.equal(
      (await readdir(folder, { recursive: true })).filter((name) => name.endsWith('.mkv')).length,
      5
    )
  } finally {
    breakLookup('')
    await db.query('DELETE FROM folder_checks WHERE root_folder_id=$1', [root])
    await db.query('DELETE FROM movies WHERE root_folder_id=$1', [root])
    await db.query('DELETE FROM import_lists WHERE id=$1', [list])
    await db.query('DELETE FROM root_folders WHERE id=$1', [root])
    await db.query("DELETE FROM app_settings WHERE key='tmdbApiKey'")
    await rm(folder, { recursive: true, force: true })
  }
  console.log('Passed asking about films that a list may have under another title')
}
