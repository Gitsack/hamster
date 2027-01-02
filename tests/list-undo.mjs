// Syncing an import list after a folder addition was undone. A movie whose file is still
// there, or may be, is added without a request, so nothing downloads it again. Everything
// else is requested as before. Called by fresh.mjs, with TMDB served by requests.mjs.
import assert from 'node:assert/strict'
import { mkdir, readdir, rename, rm, stat, utimes, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { confirmUndo } from './undo-preview.mjs'
import { breakLookup, byId, finds } from './bulk-import.mjs'

const comet = ['910014', 'Paper Comet', 2018]
const orchard = ['910011', 'Slow Orchard', 2020]
const lullaby = ['910012', 'Iron Lullaby', 2011]
const harvest = ['910013', 'Plain Harvest', 2022]
// Another film with the title and the year of the first.
const twin = ['910015', 'Paper Comet', 2018]
const undone = [comet, orchard, lullaby]
const path = ([, title, year]) => `${title} (${year})/${title}.${year}.720p.mkv`

export async function checkListUndo(api, db, env, viewer, admin) {
  const folder = join(env.HAMSTER_MEDIA_ROOT, 'List shelf')
  const aged = new Date(Date.now() - 40 * 86_400_000)
  const place = async (film, text = 'invented ' + film[0]) => {
    const file = join(folder, path(film))
    await mkdir(dirname(file), { recursive: true })
    await writeFile(file, text)
    await utimes(file, aged, aged)
  }
  for (const film of undone) await place(film)
  // Keeps the storage recognizable while everything else is away.
  await writeFile(join(folder, 'Shelf note.mkv'), 'invented')
  const ids = [...undone, harvest, twin, ['910016'], ['910017']].map(([id]) => id)
  const clear = () =>
    db.query(
      "DELETE FROM movies WHERE root_folder_id=$1 OR tmdb_id=ANY($2) OR imdb_id ~ '^tt9[19]00'",
      [root, ids]
    )
  const {
    rows: [{ id: root }],
  } = await db.query(
    `INSERT INTO root_folders(name,path,media_type,created_at) VALUES('List shelf',$1,'movies',now()) RETURNING id`,
    [folder]
  )
  await db.query(
    `INSERT INTO app_settings(key,value,created_at) VALUES('tmdbApiKey','"fixture"',now()) ON CONFLICT(key) DO NOTHING`
  )
  const settle = async (id, phase) => {
    for (let i = 0; ; i++) {
      const check = await api('imports/folders/' + id)
      if (check.phase === phase) return check
      assert.ok(!check.interrupted && i < 600, `Still ${check.phase}: ${check.error}`)
      await sleep(50)
    }
  }
  const add = async () => {
    const { id } = await api('imports/folders', { rootId: root })
    const { revision } = await settle(id, 'review')
    await api(`imports/folders/${id}/add`, { revision, mounted: true })
    return settle(id, 'added')
  }
  const undo = async ({ id }) => {
    await confirmUndo(api, id)
    await sleep(50)
    return settle(id, 'added')
  }
  const list = async (name, type) =>
    (
      await api(
        'import-lists',
        {
          name,
          type,
          mediaType: 'movies',
          settings: type === 'imdb_list' ? { imdbListId: 'ls1234' } : {},
          rootFolderId: root,
          autoAdd: true,
          enabled: true,
        },
        'POST',
        201
      )
    ).id
  const lists = {
    imdb: await list('IMDb films', 'imdb_list'),
    simkl: await list('Simkl films', 'simkl_watchlist'),
  }
  // The body of a sync. Simkl items have a TMDB ID, IMDb ones only their own.
  const prepare = async (source, films) => {
    if (source === 'imdb')
      return {
        csv: [
          'Const,Title,Title Type,Year',
          ...films.map(([id, title, year]) => `tt${id},${title},Movie,${year}`),
        ].join('\n'),
      }
    const items = films.map(([id, title, year]) => [
      id,
      { title, year, kind: 'movie', status: 'plantowatch', tmdbId: Number(id) },
    ])
    await db.query(
      `INSERT INTO app_settings(key,value,created_at) VALUES('simklLibrary',$1,now())
       ON CONFLICT(key) DO UPDATE SET value=excluded.value`,
      [JSON.stringify({ items: Object.fromEntries(items) })]
    )
    return {}
  }
  const sync = async (source, films, more) =>
    api(`import-lists/${lists[source]}/sync`, { ...(await prepare(source, films)), ...more })
  // Title, state and whether it is certain. Simkl items have no order.
  const held = (result) =>
    result.held
      .sort((a, b) => a.title.localeCompare(b.title))
      .map((movie) => {
        assert.deepEqual(movie.folders, [{ id: root, name: 'List shelf' }])
        return [movie.title, movie.state, movie.unsure ? 'unsure' : 'sure'].join(' ')
      })
  const library = async () =>
    Object.fromEntries(
      (
        await db.query('SELECT title,requested,has_file FROM movies WHERE root_folder_id=$1', [
          root,
        ])
      ).rows.map((row) => [row.title, row.has_file ? 'file' : row.requested ? 'wanted' : 'calm'])
    )
  const question = async (id) => (await api('imports/leftover?kind=movie&id=' + id)).leftover
  const gone = join(folder, '..', 'List shelf away')

  try {
    await clear()
    byId.length = 0
    const linked = await add()
    // One lookup of each film tells its IMDb ID, and no later check asks again.
    const lookedUp = undone.map(([id]) => id).sort()
    assert.deepEqual([...byId].sort(), lookedUp)
    const saved = async () =>
      (
        await db.query(
          'SELECT imdb_id FROM movies WHERE root_folder_id=$1 AND has_file ORDER BY 1',
          [root]
        )
      ).rows.map((row) => row.imdb_id)
    assert.deepEqual(
      await saved(),
      lookedUp.map((id) => 'tt' + id)
    )
    await undo(linked)
    assert.deepEqual(await library(), {}, 'Nothing is left in the library')
    await undo(await add())
    assert.equal(byId.length, 3, 'The IDs of the undone addition are used again')
    await rm(join(folder, dirname(path(lullaby))), { recursive: true })
    const mixed = [...undone, harvest]
    const tree = async () =>
      Promise.all(
        (await readdir(folder, { recursive: true })).sort().map(async (name) => {
          const info = await stat(join(folder, name))
          return [name, info.ino, info.size, info.mtimeMs].join('|')
        })
      )

    let disk
    for (const source of ['simkl', 'imdb']) {
      await place(orchard, 'edited before ' + source)
      disk = await tree()
      const preview = await sync(source, mixed, { preview: true })
      assert.deepEqual([preview.itemsFound, preview.itemsAdded, preview.held], [4, 0, []], source)
      assert.deepEqual(await library(), {}, 'A preview adds nothing')

      const first = await sync(source, mixed)
      assert.deepEqual(
        [first.itemsFound, first.itemsAdded, first.itemsExisting, first.errors],
        [4, 4, 0, []]
      )
      assert.deepEqual(
        held(first),
        ['Paper Comet present sure', 'Slow Orchard changed sure'],
        source
      )
      const calm = {
        'Paper Comet': 'calm',
        'Slow Orchard': 'calm',
        // Its file is gone and the storage is there, so it is requested as before.
        'Iron Lullaby': 'wanted',
        'Plain Harvest': 'wanted',
      }
      assert.deepEqual(await library(), calm, source)

      // Told once. Another sync changes neither the entries nor a decision made since.
      const [movie] = first.held
      const again = await sync(source, mixed)
      assert.deepEqual([again.itemsAdded, again.itemsExisting, again.held], [0, 4, []])
      assert.deepEqual(await library(), calm)
      // The page of the movie knows only the library ID if it came from IMDb.
      assert.equal((await question(movie.id)).state, 'present')
      await api('movies/' + movie.id, { requested: true }, 'PUT')
      await sync(source, mixed)
      assert.deepEqual(
        await library(),
        { ...calm, 'Paper Comet': 'wanted' },
        'An explicit request stays'
      )
      await clear()

      // The storage is away, so nobody can tell. Once it is back, a sync still decides nothing.
      await rename(folder, gone)
      const offline = await sync(source, mixed)
      assert.deepEqual(held(offline), [
        'Iron Lullaby unknown sure',
        'Paper Comet unknown sure',
        'Slow Orchard unknown sure',
      ])
      const waiting = { ...calm, 'Iron Lullaby': 'calm' }
      assert.deepEqual(await library(), waiting, source)
      await rename(gone, folder)
      assert.deepEqual((await sync(source, mixed)).held, [])
      assert.deepEqual(await library(), waiting)
      const [missing, found] = offline.held
      assert.equal((await question(found.id)).state, 'present')
      // Gone after all: requesting it on its page needs no further question.
      assert.equal(await question(missing.id), null)
      await api('movies/' + missing.id, { requested: true }, 'PUT')

      // The other way is a check of the folder. It links the file to the entry of the list.
      const batch = await add()
      assert.equal((await library())['Paper Comet'], 'file')
      const { rows } = await db.query(
        "SELECT id FROM movies WHERE title='Paper Comet' AND root_folder_id=$1",
        [root]
      )
      assert.deepEqual(rows, [{ id: found.id }], 'There must be one entry')
      assert.equal(await question(found.id), null)
      await sync(source, mixed)
      assert.equal((await library())['Paper Comet'], 'file')
      await undo(batch)
      await clear()
    }

    // Different films may share title and year. Their IMDb IDs tell them apart.
    finds.length = 0
    let result = await sync('imdb', [twin])
    assert.deepEqual([result.itemsAdded, result.held, result.deferred], [1, [], []])
    assert.deepEqual(finds, [], 'Saved IDs need no lookup')
    assert.deepEqual(await library(), { 'Paper Comet': 'wanted' }, 'Another film is requested')
    const { rows } = await db.query("SELECT id FROM movies WHERE imdb_id='tt910015'")
    assert.equal(await question(rows[0].id), null)
    await clear()
    // Both on one list. The file goes to the film it belongs to.
    result = await sync('imdb', [comet, twin])
    assert.deepEqual([result.itemsAdded, held(result)], [2, ['Paper Comet present sure']])
    const both = await add()
    const entries = await db.query(
      'SELECT tmdb_id,requested,has_file FROM movies WHERE root_folder_id=$1 AND title=$2 ORDER BY 1',
      [root, 'Paper Comet']
    )
    assert.deepEqual(entries.rows, [
      { tmdb_id: comet[0], requested: false, has_file: true },
      // Known by its IMDb ID only, so nobody had to ask TMDB.
      { tmdb_id: null, requested: true, has_file: false },
    ])
    await undo(both)
    await clear()
    // IMDb often has another title. The film is still the same, and so is its entry later on.
    const renamed = [comet[0], 'La comete de papier', 2018]
    result = await sync('imdb', [renamed])
    assert.deepEqual(held(result), ['La comete de papier present sure'])
    await undo(await add())
    assert.equal(
      (
        await db.query('SELECT id FROM movies WHERE root_folder_id=$1 AND tmdb_id=$2', [
          root,
          comet[0],
        ])
      ).rows.length,
      1
    )
    await clear()

    // Two more files. One names its IMDb ID, and one names two.
    const [anchor, kite] = [
      ['910016', 'Velvet Anchor', 2015],
      ['910017', 'Copper Kite', 2015],
    ]
    const tagged = 'Velvet Anchor (2015) {imdb-tt910016}/Velvet Anchor [IMDBID=TT910016].mkv'
    const doubtful = 'Copper Kite (2015) {imdb-tt910017}/Copper Kite {imdb-tt910099}.mkv'
    for (const file of [tagged, doubtful]) {
      await mkdir(dirname(join(folder, file)), { recursive: true })
      await writeFile(join(folder, file), 'invented ' + file)
      await utimes(join(folder, file), aged, aged)
    }
    disk = await tree()
    const known = await add()
    const entry = async (title) =>
      (await db.query('SELECT id FROM movies WHERE root_folder_id=$1 AND title=$2', [root, title]))
        .rows[0].id
    await api(`movies/${await entry('Paper Comet')}/refresh`, {})
    await undo(known)
    assert.deepEqual(await library(), {})

    // Every ID is known, so an outage changes nothing: films are recognized under any title, and
    // others are requested, even with the title and year of an undone one. Nobody asks TMDB.
    const other = ([id, , year], title) => [id, title, year]
    const abroad = [
      other(comet, 'Papierkomet'),
      other(anchor, 'Samtanker'),
      other(kite, 'Kupferdrachen'),
      other(orchard, 'Langsamer Garten'),
      ['990001', 'Tin Harbor', 2018],
      ['990002', 'Copper Kite', 2015],
      twin,
    ]
    breakLookup('find')
    finds.length = 0
    result = await sync('imdb', abroad)
    assert.deepEqual(held(result), [
      'Kupferdrachen present sure',
      'Langsamer Garten present sure',
      'Papierkomet present sure',
      'Samtanker present sure',
    ])
    assert.deepEqual([result.deferred, result.deferredReason, finds], [[], null, []])
    const outage = {
      Papierkomet: 'calm',
      Samtanker: 'calm',
      Kupferdrachen: 'calm',
      'Langsamer Garten': 'calm',
      'Tin Harbor': 'wanted',
      'Copper Kite': 'wanted',
      'Paper Comet': 'wanted',
    }
    assert.deepEqual(await library(), outage)
    assert.equal((await question(await entry('Samtanker'))).state, 'present')
    assert.equal(await question(await entry('Paper Comet')), null)
    // A check gives each file to its film, whatever the list calls it.
    breakLookup('')
    const back = await add()
    assert.deepEqual(await library(), {
      ...outage,
      Papierkomet: 'file',
      Samtanker: 'file',
      Kupferdrachen: 'file',
      'Langsamer Garten': 'file',
    })
    await undo(back)
    await clear()

    // Checks from before IDs were saved, or while TMDB could not tell them.
    await db.query(
      `UPDATE folder_check_titles SET snapshot=snapshot-'imdb'
       WHERE check_id IN (SELECT id FROM folder_checks WHERE root_folder_id=$1)`,
      [root]
    )
    breakLookup('ids')
    const blank = await add()
    assert.deepEqual(
      await saved(),
      [null, null, null, null],
      'A failed lookup of the ID stops no addition'
    )
    await undo(blank)
    await clear()

    // TMDB does not know the ID: title and year are only a hint. Another year is another film.
    breakLookup('')
    const stranger = ['777', 'Copper Kite', 2015]
    result = await sync('imdb', [stranger, harvest])
    assert.deepEqual([held(result), result.deferred], [['Copper Kite present unsure'], []])
    assert.deepEqual(await library(), { 'Copper Kite': 'calm', 'Plain Harvest': 'wanted' })
    assert.equal((await question(result.held[0].id)).unsure, true)
    await clear()
    result = await sync('imdb', [['778', 'Copper Kite', 2017]])
    assert.deepEqual([result.itemsAdded, result.held], [1, []])
    await clear()

    // TMDB does not answer. What could be an undone film is left for the next sync, the rest
    // goes on. A path that names the ID still tells, and so does a file that is gone.
    const renamedKite = other(kite, 'Kupferdrachen')
    const shelf = [
      other(comet, 'Papierkomet'),
      other(anchor, 'Samtanker'),
      renamedKite,
      ['990003', 'Slow Tram', 2016],
      twin,
      // Its file was removed above, and no other film is from around then.
      lullaby,
      ['990004', 'Far Mill', 1990],
    ]
    const left = [
      { title: 'Papierkomet', year: 2018 },
      { title: 'Kupferdrachen', year: 2015 },
      { title: 'Slow Tram', year: 2016 },
      { title: 'Paper Comet', year: 2018 },
    ]
    breakLookup('find')
    const outcome = { Samtanker: 'calm', 'Iron Lullaby': 'wanted', 'Far Mill': 'wanted' }
    for (const added of [3, 0, 0]) {
      finds.length = 0
      result = await sync('imdb', shelf)
      assert.deepEqual(result.deferred, left)
      assert.deepEqual(
        [result.itemsFound, result.itemsAdded, result.itemsExisting, result.errors],
        [7, added, 3 - added, []]
      )
      assert.deepEqual(held(result), added ? ['Samtanker present sure'] : [])
      assert.match(result.deferredReason, /TMDB/)
      assert.deepEqual(await library(), outcome, 'Nothing is saved for what was left')
      for (const id of [lullaby[0], '990004'])
        assert.ok(!finds.includes('tt' + id), 'No lookup for a film that cannot be meant')
    }
    result = await sync('imdb', shelf, { preview: true })
    assert.deepEqual([result.deferred, result.deferredReason], [[], null])
    // A TMDB ID from the list itself needs no lookup, so nothing is left there.
    result = await sync('simkl', [comet])
    assert.deepEqual([held(result), result.deferred], [['Paper Comet present sure'], []])
    await db.query('DELETE FROM movies WHERE tmdb_id=$1', [comet[0]])

    // TMDB is back. The same list picks up what was left, once.
    breakLookup('')
    result = await sync('imdb', shelf)
    assert.deepEqual([result.itemsAdded, result.itemsExisting, result.deferred], [4, 3, []])
    assert.deepEqual(held(result), ['Kupferdrachen present sure', 'Papierkomet present sure'])
    const recovered = {
      ...outcome,
      Papierkomet: 'calm',
      Kupferdrachen: 'calm',
      'Slow Tram': 'wanted',
      'Paper Comet': 'wanted',
    }
    assert.deepEqual(await library(), recovered)
    finds.length = 0
    result = await sync('imdb', shelf)
    assert.deepEqual([result.itemsAdded, result.itemsExisting, result.held], [0, 7, []])
    assert.deepEqual([await library(), finds], [recovered, []])
    const { rows: counted } = await db.query(
      'SELECT count(*)::int AS n FROM movies WHERE root_folder_id=$1',
      [root]
    )
    assert.equal(counted[0].n, 7, 'There must be one entry each')
    await clear()

    // Without a key there is nobody to wait for: this stays as it was.
    await db.query("DELETE FROM app_settings WHERE key='tmdbApiKey'")
    finds.length = 0
    result = await sync('imdb', [other(kite, 'Kupfervogel'), stranger, twin])
    assert.deepEqual(held(result), ['Copper Kite present unsure', 'Paper Comet present unsure'])
    assert.deepEqual([result.itemsAdded, result.deferred, finds], [3, [], []])
    assert.equal((await library()).Kupfervogel, 'wanted')
    await db.query(
      `INSERT INTO app_settings(key,value,created_at) VALUES('tmdbApiKey','"fixture"',now())`
    )
    await clear()

    // All lists at once say the same. Members get neither the sync nor names.
    await prepare('simkl', [comet])
    await api('import-lists/' + lists.imdb, undefined, 'DELETE', 204)
    const send = (route) =>
      fetch(`http://${env.BIND_ADDR}/api/v1/import-lists/${route}`, {
        method: 'POST',
        headers: { Authorization: 'Bearer ' + viewer.token },
      })
    for (const route of ['sync-all', lists.simkl + '/sync']) {
      const denied = await send(route)
      assert.equal(denied.status, 403)
      assert.ok(!/List shelf|Paper Comet/.test(await denied.text()))
    }
    const all = (await api('import-lists/sync-all', {})).results.find(
      (row) => row.listId === lists.simkl
    )
    assert.deepEqual([held(all), all.deferred], [['Paper Comet present sure'], []])
    const seen = await api('movies', undefined, 'GET', 200, viewer.token)
    assert.ok(!JSON.stringify(seen).includes(path(comet)), 'Members get no path')
    assert.deepEqual(await tree(), disk, 'No file may change')
  } finally {
    breakLookup('')
    await clear()
    await db.query('DELETE FROM import_lists WHERE root_folder_id=$1', [root])
    await db.query('DELETE FROM folder_checks WHERE root_folder_id=$1', [root])
    await db.query('DELETE FROM root_folders WHERE id=$1', [root])
    await db.query("DELETE FROM app_settings WHERE key IN ('tmdbApiKey','simklLibrary')")
    await rm(folder, { recursive: true, force: true })
  }
  console.log('Passed syncing import lists after an undone addition')
}
