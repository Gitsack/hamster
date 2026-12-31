// Movies that a folder check linked while their IMDb ID could not be looked up. IMDb lists may
// call them something else, so a sync must not request them a second time. And a file must not
// go to the entry of an IMDb list only because title and year agree. Called by fresh.mjs, with
// TMDB served by requests.mjs.
import assert from 'node:assert/strict'
import { mkdir, rm, utimes, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { confirmUndo } from './undo-preview.mjs'
import { breakLookup, byId, finds } from './bulk-import.mjs'

const comet = ['910014', 'Paper Comet', 2018]
// Another film with the same title and year.
const twin = ['910015', 'Paper Comet', 2018]
const orchard = ['910011', 'Slow Orchard', 2020]
const lullaby = ['910012', 'Iron Lullaby', 2011]
const anchor = ['910016', 'Velvet Anchor', 2015]
const path = ([, title, year]) => `${title} (${year})/${title}.${year}.720p.mkv`
const named = ([id, , year], title) => [id, title, year]

export async function checkKeptImports(api, db, env) {
  const folder = join(env.HAMSTER_MEDIA_ROOT, 'Kept shelf')
  const aged = new Date(Date.now() - 40 * 86_400_000)
  const place = async (name) => {
    const file = join(folder, name)
    await mkdir(dirname(file), { recursive: true })
    await writeFile(file, 'invented ' + name)
    await utimes(file, aged, aged)
  }
  await place('Shelf note.mkv')
  const {
    rows: [{ id: root }],
  } = await db.query(
    `INSERT INTO root_folders(name,path,media_type,created_at) VALUES('Kept shelf',$1,'movies',now()) RETURNING id`,
    [folder]
  )
  const key = (on) =>
    db.query(
      on
        ? `INSERT INTO app_settings(key,value,created_at) VALUES('tmdbApiKey','"fixture"',now()) ON CONFLICT(key) DO NOTHING`
        : "DELETE FROM app_settings WHERE key='tmdbApiKey'"
    )
  await key(true)
  const settle = async (id, phase) => {
    for (let i = 0; ; i++) {
      const check = await api('imports/folders/' + id)
      if (check.phase === phase) return check
      assert.ok(!check.interrupted && i < 600, `Still ${check.phase}: ${check.error}`)
      await sleep(50)
    }
  }
  const review = async () => settle((await api('imports/folders', { rootId: root })).id, 'review')
  const add = async (check) => {
    const { revision } = await api('imports/folders/' + check.id)
    await api(`imports/folders/${check.id}/add`, { revision, mounted: true })
    return settle(check.id, 'added')
  }
  const undo = async ({ id }) => {
    await confirmUndo(api, id)
    await sleep(50)
    return settle(id, 'added')
  }
  const create = async (name, type, settings) =>
    (
      await api(
        'import-lists',
        {
          name,
          type,
          mediaType: 'movies',
          settings,
          rootFolderId: root,
          autoAdd: true,
          enabled: true,
        },
        'POST',
        201
      )
    ).id
  const imdb = await create('Kept IMDb films', 'imdb_list', { imdbListId: 'ls1234' })
  const simkl = await create('Kept Simkl films', 'simkl_watchlist', {})
  /** What a sync did: added, existing, held and left for the next one, then the lookups. */
  const sync = async (films) => {
    finds.length = 0
    const csv = [
      'Const,Title,Title Type,Year',
      ...films.map(([id, title, year]) => `tt${id},${title},Movie,${year}`),
    ].join('\n')
    const result = await api(`import-lists/${imdb}/sync`, { csv })
    assert.deepEqual(result.errors, [])
    assert.equal(!!result.deferredReason, !!result.deferred.length)
    return [
      result.itemsAdded,
      result.itemsExisting,
      result.held.map((movie) => movie.title),
      result.deferred.map((movie) => movie.title),
      [...finds].sort(),
    ]
  }
  // Title, IDs and state of everything in this folder.
  const library = async () =>
    (
      await db.query(
        'SELECT title,tmdb_id,imdb_id,requested,has_file FROM movies WHERE root_folder_id=$1 ',
        [root]
      )
    ).rows.map((row) =>
      [
        row.title,
        row.tmdb_id ?? '-',
        row.imdb_id ?? '-',
        row.has_file ? 'file' : row.requested ? 'wanted' : 'calm',
      ].join(' ')
    )
  const holds = async (rows, why) =>
    assert.deepEqual((await library()).sort(), [...rows].sort(), why)
  const clear = async () => {
    await db.query('DELETE FROM folder_checks WHERE root_folder_id=$1', [root])
    await db.query('DELETE FROM movies WHERE root_folder_id=$1', [root])
  }
  const file = (check, name) => check.files.find((row) => row.path === name)
  const state = (check, name) => {
    const { state, reason, selected } = file(check, name)
    return [state, reason, selected].join(' ')
  }
  const select = (check, ids, selected = true) =>
    api(`imports/folders/${check.id}/files`, { ids, selected }, 'PATCH')

  try {
    // Linked while the ID lookups failed. An entry that knew no TMDB ID still has none.
    const tagged = 'Velvet Anchor (2015) {imdb-tt910016}/Velvet Anchor.mkv'
    for (const name of [path(comet), path(orchard), path(lullaby), tagged]) await place(name)
    const blank = () =>
      db.query(
        `INSERT INTO movies(title,year,has_file,requested,monitored,root_folder_id,created_at)
         VALUES('Iron Lullaby',2011,false,false,false,$1,now())`,
        [root]
      )
    await blank()
    breakLookup('ids')
    const linked = await add(await review())
    const kept = [
      'Iron Lullaby - - file',
      'Paper Comet 910014 - file',
      'Slow Orchard 910011 - file',
      'Velvet Anchor 910016 - file',
    ]
    await holds(kept)

    // TMDB cannot tell what is what. Only entries that could be a linked film wait, and no sync
    // adds one twice. A path that names the ID needs no answer.
    const [papier, wiege] = [named(comet, 'Papierkomet'), named(lullaby, 'Wiegenlied')]
    const tin = ['990001', 'Tin Harbor', 2018]
    const mill = ['990004', 'Far Mill', 1990]
    const shelf = [papier, wiege, tin, mill, named(anchor, 'Samtanker')]
    const waiting = ['Papierkomet', 'Wiegenlied', 'Tin Harbor']
    const milled = ['Far Mill - tt990004 wanted', ...kept]
    breakLookup('find')
    for (const added of [1, 0, 0]) {
      const [n, existing, held, left, asked] = await sync(shelf)
      assert.deepEqual([n, existing, held, left], [added, 2 - added, [], waiting])
      assert.ok(!asked.includes('tt990004'), 'No lookup for a film that cannot be meant')
      await holds(milled, 'Nothing is saved for what was left')
    }

    // TMDB is back: the linked films are recognized, and the unrelated one is requested.
    breakLookup('')
    const [n, existing, held, left, asked] = await sync(shelf)
    assert.deepEqual([n, existing, held, left], [1, 4, [], []])
    assert.deepEqual(asked, ['tt910012', 'tt910014', 'tt910016', 'tt990001'])
    const harbor = [...milled, 'Tin Harbor - tt990001 wanted']
    await holds(harbor, 'No second entry')

    // The answers are saved, so nothing is asked again and an outage changes nothing. Films
    // around the same year no longer wait for them.
    breakLookup('find')
    const later = ['990002', 'Late Tide', 2018]
    assert.deepEqual(await sync([...shelf, later]), [1, 5, [], [], []])
    await holds([...harbor, 'Late Tide - tt990002 wanted'])
    // That holds while the file is away, since the movie is in the library.
    await rm(join(folder, path(comet)))
    assert.deepEqual(await sync([papier]), [0, 1, [], [], []])
    await place(path(comet))

    // Another film from that year is requested if TMDB says so, or does not know its ID.
    breakLookup('')
    const pear = ['777', 'Glass Pear', 2020]
    assert.deepEqual(await sync([named(twin, 'Kometa'), pear]), [2, 0, [], [], ['tt777']])
    assert.ok((await library()).includes('Kometa - tt910015 wanted'))
    assert.ok((await library()).includes('Glass Pear - tt777 wanted'))

    // A list with TMDB IDs needs no lookup, also for the entry that has none.
    await db.query(
      `INSERT INTO app_settings(key,value,created_at) VALUES('simklLibrary',$1,now())`,
      [
        JSON.stringify({
          items: {
            1: {
              title: 'Wiegenlied',
              year: 2011,
              kind: 'movie',
              status: 'plantowatch',
              tmdbId: 910012,
            },
          },
        }),
      ]
    )
    finds.length = 0
    const other = await api(`import-lists/${simkl}/sync`, {})
    assert.deepEqual([other.itemsAdded, other.itemsExisting, finds], [0, 1, []])

    // The saved IDs outlive an undo, like those of the check itself.
    await undo(linked)
    breakLookup('find')
    assert.deepEqual(await sync([papier]), [1, 0, ['Papierkomet'], [], []])
    assert.ok((await library()).includes('Papierkomet 910014 tt910014 calm'))

    // Without a key nothing is looked up or left, as before.
    await clear()
    breakLookup('ids')
    await add(await review())
    await key(false)
    assert.deepEqual(await sync([papier, named(anchor, 'Samtanker')]), [2, 0, [], [], []])
    await key(true)
    await clear()

    // The entry of a list has the title and the year of a file, but is another film. While its
    // IMDb ID cannot be compared, a person decides about each file.
    for (const name of [path(lullaby), tagged])
      await rm(join(folder, dirname(name)), { recursive: true })
    breakLookup('')
    assert.deepEqual(await sync([twin]), [1, 0, [], [], []])
    const wanted = 'Paper Comet - tt910015 wanted'
    breakLookup('ids')
    let check = await review()
    const ask = 'choice imdb_entry false'
    assert.equal(state(check, path(comet)), ask)
    assert.equal(state(check, path(orchard)), 'ready  true')
    assert.equal(check.totals.open, 2, 'The movie and the note without a name')
    // Selecting everything is no answer.
    const all = [path(comet), path(orchard)].map((name) => file(check, name).id)
    await select(check, all)
    check = await api('imports/folders/' + check.id)
    assert.equal(state(check, path(comet)), ask)
    assert.equal(check.totals.selected, 1)
    const partly = await add(check)
    await holds([wanted, 'Slow Orchard 910011 - file'])
    // Once TMDB answers, a new check tells the two films apart without a question.
    breakLookup('')
    check = await review()
    assert.equal(state(check, path(comet)), 'ready  true')
    const apart = await add(check)
    await holds(['Paper Comet 910014 tt910014 file', wanted, 'Slow Orchard 910011 - file'])
    for (const done of [apart, partly]) await undo(done)
    await clear()

    // An entry that appears after a file was selected is a new question.
    breakLookup('ids')
    check = await review()
    await select(check, [file(check, path(comet)).id])
    const before = await api('imports/folders/' + check.id)
    assert.equal(state(before, path(comet)), 'ready  true')
    // The film itself this time.
    assert.deepEqual((await sync([comet])).slice(0, 4), [1, 0, [], []])
    check = await api('imports/folders/' + check.id)
    assert.equal(state(check, path(comet)), ask)
    await api(
      `imports/folders/${check.id}/add`,
      { revision: before.revision, mounted: true },
      'POST',
      409
    )
    // Confirmed, it goes to that entry.
    await select(check, [file(check, path(comet)).id])
    check = await api('imports/folders/' + check.id)
    assert.equal(state(check, path(comet)), 'choice imdb_entry true')
    assert.equal(check.totals.filled, 1)
    let done = await add(check)
    await holds(['Paper Comet - tt910014 file', 'Slow Orchard 910011 - file'])
    await undo(done)
    // With its ID there is nothing to confirm.
    breakLookup('')
    check = await review()
    assert.equal(state(check, path(comet)), 'ready  true')
    assert.equal(check.totals.filled, 1)

    // Two files for such an entry: choosing one says the same about it.
    breakLookup('ids')
    const second = path(comet).replace('720p', '1080p')
    await place(second)
    await db.query(
      "UPDATE folder_check_titles SET snapshot=snapshot-'imdb' WHERE check_id IN (SELECT id FROM folder_checks WHERE root_folder_id=$1)",
      [root]
    )
    check = await review()
    const pair = [path(comet), second]
    assert.deepEqual(
      pair.map((name) => state(check, name)),
      Array(2).fill('choice imdb_duplicate false')
    )
    await select(
      check,
      pair.map((name) => file(check, name).id)
    )
    check = await api('imports/folders/' + check.id)
    assert.ok(pair.every((name) => !file(check, name).selected))
    await select(check, [file(check, second).id])
    check = await api('imports/folders/' + check.id)
    assert.deepEqual(
      pair.map((name) => file(check, name).selected),
      [false, true]
    )
    await rm(join(folder, second))

    // Without a key, title and year are all there is. That does not prove the entry of an IMDb
    // list either, but one without any ID is matched as before.
    await key(false)
    await rm(join(folder, dirname(path(orchard))), { recursive: true })
    await place(path(lullaby))
    await blank()
    byId.length = 0
    check = await review()
    assert.equal(state(check, path(comet)), ask)
    assert.equal(state(check, path(lullaby)), 'ready  true')
    assert.deepEqual(byId, [])
  } finally {
    breakLookup('')
    await clear()
    await db.query('DELETE FROM import_lists WHERE root_folder_id=$1', [root])
    await db.query('DELETE FROM root_folders WHERE id=$1', [root])
    await db.query("DELETE FROM app_settings WHERE key IN ('tmdbApiKey','simklLibrary')")
    await rm(folder, { recursive: true, force: true })
  }
  console.log('Passed syncing and checking linked movies without an IMDb ID')
}
