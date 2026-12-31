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

    // The answer means nothing once its entry is another film. The question is back, and
    // checking again looks this film up, too.
    await place(comet)
    await reset()
    breakLookup('ids')
    found = await check()
    const gone = listed(found, 'Papierkomet').id
    found = await say(found, 'Paper Comet', { sameAs: gone })
    assert.equal(states(found)[comet], 'add')
    await db.query(`UPDATE movies SET tmdb_id='1' WHERE id=$1`, [gone])
    found = await api('imports/folders/' + found.id)
    assert.equal(states(found)[comet], 'maybe_listed')
    assert.equal(title(found, 'Paper Comet').lookAgain, true)
    breakLookup('')
    byId.length = 0
    found = await again(found)
    assert.deepEqual(byId.map(String), ['910014'], 'Looked up again')
    assert.equal(title(found, 'Paper Comet').choice.imdbId, 'tt910014')
    assert.equal(title(found, 'Paper Comet').near, 0)

    // Two names of one film. The number in one name gets its IMDb ID from TMDB, the other
    // name does not. What TMDB confirmed counts for both, whichever file comes first.
    for (const [tagged, plain] of [
      ['A/Komet {tmdb-910014}.mkv', 'Z/Paper Comet 2018.mkv'],
      ['Z/Komet {tmdb-910014}.mkv', 'A/Paper Comet 2018.mkv'],
    ]) {
      await place(tagged, plain)
      const answerOnce = () => {
        let n = 0
        breakLookup((kind) => kind === 'id' && n++ > 0 && { status: 500 })
      }
      const imdb = async (found) =>
        (
          await db.query(
            `SELECT f.relative_path AS path,m.title FROM folder_check_files f JOIN movies m ON m.id=f.item_id WHERE f.check_id=$1 AND f.state='added'`,
            [found.id]
          )
        ).rows
      await reset()
      answerOnce()
      found = await check()
      const harbor = async () =>
        (
          await db.query(`SELECT id FROM movies WHERE title='Tin Harbor' AND root_folder_id=$1`, [
            root,
          ])
        ).rows[0].id
      const titleOf = (path) => found.titles.find((row) => row.id === file(found, path).titleId)
      const answer = async (path, body, expected) => {
        const reply = await api(
          `imports/folders/${found.id}/titles/${titleOf(path).id}`,
          body,
          'PATCH',
          expected
        )
        found = await api('imports/folders/' + found.id)
        return reply
      }
      // A page from before, or a client that asks for it anyway.
      const refused = await answer(plain, { sameAs: await harbor() }, 409)
      assert.match(refused.error, /TMDB/)
      for (const path of [tagged, plain]) {
        assert.equal(titleOf(path).libraryTitle, 'Papierkomet', path)
        assert.equal(titleOf(path).choice.imdbId, 'tt910014')
        assert.equal(file(found, path).reason, 'duplicate')
        assert.equal(file(found, path).selected, false)
      }
      assert.deepEqual(await library(), wanted)

      // The wrong answer comes first, while TMDB is away, and TMDB contradicts it later.
      await reset()
      breakLookup('ids')
      found = await check()
      assert.equal(titleOf(tagged).state, 'waiting')
      await answer(plain, { sameAs: await harbor() })
      assert.equal(titleOf(plain).libraryTitle, 'Tin Harbor')
      assert.equal(file(found, plain).selected, true)
      const { revision: old } = found
      breakLookup('')
      found = await again(found)
      const disputed = () => {
        assert.equal(titleOf(plain).conflict, 'Tin Harbor')
        assert.equal(titleOf(tagged).conflict, null)
        assert.equal(titleOf(plain).libraryTitle, 'Papierkomet')
        assert.equal(file(found, plain).reason, 'conflict_duplicate')
        assert.equal(file(found, tagged).reason, 'duplicate')
        assert.equal(found.totals.selected, 0)
        assert.equal(found.totals.open, 1)
      }
      disputed()
      await api(`imports/folders/${found.id}/add`, { revision: old, mounted: true }, 'POST', 409)
      found = await select(found, [tagged, plain])
      disputed()
      found = await again(found)
      disputed()
      await answer(plain, { sameAs: await harbor() }, 409)
      disputed()
      assert.deepEqual(await library(), wanted)

      // Recovery: confirm the film that TMDB named, with one of the files.
      found = await select(found, [plain])
      assert.deepEqual([found.totals.selected, found.totals.open], [1, 0])
      done = await add(found)
      assert.deepEqual(await imdb(done), [{ path: plain, title: 'Papierkomet' }])
      assert.deepEqual(await library(), { Papierkomet: 'file', 'Tin Harbor': 'wanted' })
      const { rows: saved } = await db.query(
        `SELECT DISTINCT snapshot->>'imdb' AS imdb FROM folder_check_titles WHERE check_id=$1 AND snapshot IS NOT NULL`,
        [done.id]
      )
      assert.deepEqual(saved, [{ imdb: 'tt910014' }])
      await undo(done)
      assert.deepEqual(await library(), wanted)

      // Or the match itself was wrong, and the file is another film.
      await reset()
      breakLookup('ids')
      found = await check()
      await answer(plain, { sameAs: await harbor() })
      breakLookup('')
      found = await again(found)
      disputed()
      await answer(plain, { title: { title: 'Low Lantern', year: 2018, providerId: '910018' } })
      assert.equal(titleOf(plain).conflict, null)
      assert.deepEqual(states(found), { [tagged]: 'add', [plain]: 'add' })
      done = await add(found)
      assert.deepEqual(await library(), {
        'Low Lantern': 'file',
        Papierkomet: 'file',
        'Tin Harbor': 'wanted',
      })
      await undo(done)

      // A right answer is simply confirmed.
      await reset()
      breakLookup('ids')
      found = await check()
      await answer(plain, { sameAs: listed(found, 'Papierkomet').id })
      breakLookup('')
      found = await again(found)
      assert.deepEqual(
        found.titles.map((row) => [row.conflict, row.libraryTitle]),
        [
          [null, 'Papierkomet'],
          [null, 'Papierkomet'],
        ]
      )
      assert.deepEqual(states(found), { [tagged]: 'duplicate', [plain]: 'duplicate' })
      assert.deepEqual(await library(), wanted)
    }

    // One file alone: checking again also asks about an answer given by hand.
    await place(comet, lantern)
    await reset()
    breakLookup('ids')
    found = await check()
    found = await say(found, 'Paper Comet', { sameAs: listed(found, 'Tin Harbor').id })
    breakLookup('')
    found = await again(found)
    assert.equal(title(found, 'Paper Comet').conflict, 'Tin Harbor')
    assert.deepEqual(states(found), { [comet]: 'conflict', [lantern]: 'add' })
    found = await say(found, 'Paper Comet', { unsure: true })
    assert.equal(title(found, 'Paper Comet').conflict, null)
    assert.equal(title(found, 'Paper Comet').libraryTitle, 'Papierkomet')
    assert.equal(states(found)[comet], 'add')
    assert.deepEqual(await library(), wanted)

    await place(comet)
    // The requested film gets its file from a download while the question is open. It stays a
    // question, also in a new check, and Yes leaves the new file out.
    const owned = 'Papierkomet (2018)/Papierkomet.2018.mkv'
    await reset()
    breakLookup('ids')
    found = await check()
    assert.equal(states(found)[comet], 'maybe_listed')
    await mkdir(dirname(join(folder, owned)), { recursive: true })
    await writeFile(join(folder, owned), 'invented ' + owned)
    await utimes(join(folder, owned), aged, aged)
    const had = listed(found, 'Papierkomet').id
    await db.query(
      `INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES($1,$2,$3,now())`,
      [had, owned, ('invented ' + owned).length]
    )
    await db.query('UPDATE movies SET has_file=true,requested=false WHERE id=$1', [had])
    const kept = { Papierkomet: 'file', 'Tin Harbor': 'wanted' }
    found = await api('imports/folders/' + found.id)
    for (const fresh of [false, true]) {
      if (fresh) found = await check()
      assert.deepEqual(states(found), { [comet]: 'maybe_listed' })
      assert.deepEqual(
        found.listed.map((row) => [row.title, row.hasFile]),
        [
          ['Papierkomet', true],
          ['Tin Harbor', false],
        ]
      )
      found = await say(found, 'Paper Comet', { sameAs: had })
      const row = file(found, comet)
      assert.deepEqual([row.state, row.reason, row.detail], ['out', 'has_file', owned])
      assert.deepEqual([found.totals.selected, found.totals.open], [0, 0])
      found = await say(found, 'Paper Comet', { unsure: true })
      assert.deepEqual(states(found), { [comet]: 'maybe_listed' }, 'Taken back')
    }
    // Nothing is added to it, so its folder does not matter.
    await db.query('UPDATE movies SET root_folder_id=NULL WHERE id=$1', [had])
    found = await say(found, 'Paper Comet', { sameAs: had })
    assert.equal(states(found)[comet], 'has_file')
    await db.query('UPDATE movies SET root_folder_id=$2 WHERE id=$1', [had, root])
    found = await say(found, 'Paper Comet', { unsure: true })
    breakLookup('')
    found = await again(found)
    assert.equal(states(found)[comet], 'has_file', 'TMDB says the same')
    assert.deepEqual(await library(), kept)

    // An entry with the title and year of the match is named with its request, for the warning.
    await place(lantern)
    await reset()
    breakLookup('ids')
    await db.query(
      `INSERT INTO movies(title,year,kind,imdb_id,requested,root_folder_id,created_at) VALUES('Low Lantern',2018,'movie','tt919998',true,$1,now())`,
      [root]
    )
    found = await check()
    assert.equal(states(found)[lantern], 'imdb_entry')
    assert.deepEqual(
      found.listed.map((row) => [row.id, row.requested, row.hasFile]),
      [[title(found, 'Low Lantern').libraryId, true, false]]
    )

    await place(comet, second, lantern, blank, ferry)

    // The key is removed during a review. What TMDB matched before stays a question.
    await reset()
    breakLookup('ids')
    found = await check()
    assert.deepEqual(states(found), open)
    await db.query("DELETE FROM app_settings WHERE key='tmdbApiKey'")
    byId.length = 0
    found = await api('imports/folders/' + found.id)
    assert.deepEqual(states(found), open)
    found = await again(found)
    assert.deepEqual(states(found), open)
    assert.deepEqual(byId, [])
    await setKey()
    breakLookup('')
    found = await again(found)
    assert.equal(title(found, 'Paper Comet').libraryTitle, 'Papierkomet')
    assert.equal(states(found)[lantern], 'add')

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
