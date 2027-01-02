// Adding a folder that already holds movies and shows. Called by fresh.mjs with automatic
// downloads on, invented files and a mock indexer, download client and TMDB. "Search missing"
// shares the scheduler's candidates, so this does not wait for its 60-second tick.
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { link, mkdir, readFile, readdir, rename, rm, stat, utimes, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { confirmUndo } from './undo-preview.mjs'

const film = (id, title, year) => ({
  id,
  title,
  release_date: year + '-05-01',
  overview: 'Invented.',
  imdb_id: 'tt' + id,
})
/** In the order in which a check looks them up. */
export const lookupTitles = [...'ABCDEFGHIJKLMNOP'].map((letter) => letter + ' Invented Reel')
const films = [
  film(910001, 'Ashen Quay', 2012),
  film(910002, 'Twin Ferns', 1998),
  film(910003, 'Twin Ferns', 1998),
  film(910004, 'Low Meadow', 2007),
  film(910005, 'Cobalt Row', 2001),
  film(910006, 'Stone Relay', 2010),
  film(910007, 'Winter Cipher', 2005),
  film(910008, 'Old Lantern', 1990),
  film(910009, 'Harbor Sparks', 2019),
  film(910010, 'Marble Static', 2016),
  // For list-undo.mjs. The last one is only known by its ID, not to searches.
  film(910011, 'Slow Orchard', 2020),
  film(910012, 'Iron Lullaby', 2011),
  film(910013, 'Plain Harvest', 2022),
  film(910014, 'Paper Comet', 2018),
  film(910015, 'Paper Comet', 2018),
  film(910016, 'Velvet Anchor', 2015),
  film(910017, 'Copper Kite', 2015),
  // For maybe-listed.mjs. TMDB has no IMDb ID of the last one.
  film(910018, 'Low Lantern', 2018),
  film(910020, 'Far Ferry', 1990),
  { ...film(910019, 'Blank Reel', 2018), imdb_id: null },
  // For id-lookups.mjs.
  ...lookupTitles.map((title, n) => film(910021 + n, title, 1961 + n)),
]
const shows = [
  { id: 920001, name: 'Tidal Row', first_air_date: '2014-02-02', overview: 'Invented.' },
  { id: 920002, name: 'Granite Choir', first_air_date: '2008-02-02', overview: 'Invented.' },
  // For bulk-undo.mjs.
  { id: 920003, name: 'Slate Harbor', first_air_date: '2011-02-02', overview: 'Invented.' },
  { id: 920004, name: 'Copper Vale', first_air_date: '2017-02-02', overview: 'Invented.' },
  { id: 920005, name: 'Quiet Ferry', first_air_date: '2003-02-02', overview: 'Invented.' },
]
const episodes = { 0: ['Bonus'], 1: ['Slack', 'Neap', 'Spring', 'Ebb'], 2: ['Rip', 'Swell', 'Calm'] }
const asked = []
let broken = ''

/** 'find' makes lookups of an IMDb ID fail, 'ids' those of a film by its TMDB ID. A function
    gets 'search' or 'id' with the title or ID, and says what is sent instead of the answer. */
export const breakLookup = (what) => (broken = what)
/** The IMDb IDs that TMDB was asked for, and the films looked up by their TMDB ID. */
export const finds = []
export const byId = []

/** What the mock TMDB of requests.mjs says about the titles in this file. */
export function folderAnswer(path, params) {
  const imdb = path.match(/^\/tmdb\/find\/tt(\d+)$/)
  if (imdb) {
    // IMDb IDs here are the TMDB ones with tt.
    finds.push('tt' + imdb[1])
    if (broken === 'find') return { status: 500 }
    const hits = params.get('external_source') === 'imdb_id' ? films : []
    return { body: { movie_results: hits.filter((hit) => hit.id === Number(imdb[1])), tv_results: [] } }
  }
  const query = params.get('query')
  const [, id, season] = path.match(/^\/tmdb\/(?:tv|movie)\/(9[12]00\d+)(?:\/season\/(\d+))?$/) ?? []
  const list = path === '/tmdb/search/movie' ? films : path === '/tmdb/search/tv' ? shows : []
  const named = list.filter((hit) => query && (hit.title ?? hit.name) === query && hit.id !== 910015)
  if (!id && !named.length && query !== 'Private Holiday Clip') return
  asked.push(query ?? id)
  const instead = typeof broken === 'function' && !season && broken(query ? 'search' : 'id', query ?? id)
  if (instead) {
    if (path.startsWith('/tmdb/movie/')) byId.push(id)
    return instead
  }
  if (query && query === broken) return { status: 500 }
  if (season) return { body: { episodes: episodes[season].map((name, i) => ({ episode_number: i + 1, name })) } }
  if (id) {
    if (path.startsWith('/tmdb/movie/')) byId.push(id)
    if (broken === 'ids') return { status: 500 }
    const hit = [...films, ...shows].find((row) => row.id === Number(id))
    return { body: { ...hit, seasons: Object.keys(episodes).map((n) => ({ season_number: Number(n) })) } }
  }
  const year = params.get('year') ?? params.get('first_air_date_year')
  const dated = (hit) => !year || (hit.release_date ?? hit.first_air_date).startsWith(year)
  // Like the real one, a search does not tell the IMDb ID.
  return { body: { results: named.filter(dated).map((hit) => ({ ...hit, imdb_id: undefined })) } }
}

const releases = ['Granite.Choir.S01E02.1080p.WEB', 'Tidal.Row.S01E03.1080p.WEB', 'Tidal.Row.S01.1080p.WEB']
releases.push('Ashen.Quay.2012.2160p.BluRay', 'Winter.Cipher.2005.2160p.BluRay', 'Low.Meadow.2007.2160p.BluRay')
const show = 'Tidal Row (2014)/'
const old = 'Granite Choir (2008)/Season 1/Granite Choir S01E01.mkv'
const files = {
  clear: 'Ashen Quay (2012)/Ashen.Quay.2012.1080p.BluRay.mkv',
  several: 'Twin Ferns (1998)/Twin Ferns.1998.mkv',
  noYear: 'Low Meadow/Low.Meadow.720p.mkv',
  sharp: 'Cobalt Row (2001)/Cobalt.Row.2001.1080p.mkv',
  small: 'Cobalt Row (2001)/Cobalt.Row.2001.480p.mkv',
  first: 'Stone Relay (2010)/Stone.Relay.2010.mkv',
  wanted: 'Winter Cipher (2005)/Winter.Cipher.2005.720p.mkv',
  taken: 'Old Lantern (1990)/Old.Lantern.1990.mkv',
  retry: 'Harbor Sparks (2019)/Harbor.Sparks.2019.mkv',
  unknown: 'Private Holiday Clip (2003).mkv',
  e1: show + 'Season 1/Tidal Row S01E01.mkv',
  e2: show + 'Season 1/Tidal Row S01E02 1080p.mkv',
  e2again: show + 'Season 1/Tidal Row S01E02 480p.mkv',
  guessed: show + 'Season 1/04 - Ebb.mkv',
  double: show + 'Season 2/Tidal Row S02E01E02.mkv',
  special: show + 'Specials/Tidal Row S00E01.mkv',
  beyond: show + 'Season 9/Tidal Row S09E01.mkv',
  old,
}

export async function checkBulkImport(api, db, env, viewer) {
  const sent = []
  const mock = createServer((req, res) => {
    if (req.method === 'POST') {
      let body = ''
      req.on('data', (part) => (body += part))
      req.on('end', () => {
        sent.push(releases.find((name) => (req.url + body).includes(name)) ?? 'unknown')
        res.end(JSON.stringify({ status: true, nzo_ids: ['folder-' + sent.length] }))
      })
    } else if (req.url.startsWith('/file')) res.end('<nzb/>')
    else
      res.end(
        `<rss><channel>${releases.map((name) => `<item><title>${name}</title><enclosure length="123" url="/file"/></item>`).join('')}</channel></rss>`
      )
  }).listen(0, '127.0.0.1')
  await once(mock, 'listening')
  const { port } = mock.address()
  const connections = []
  for (const [path, body] of [
    ['indexers', { name: 'Folder source', url: 'http://127.0.0.1:' + port }],
    ['downloadclients', { name: 'Folder client', type: 'sabnzbd', host: '127.0.0.1', port }],
  ]) {
    const full = { ...body, apiKey: 'fixture', priority: 0, enabled: true }
    connections.push([path + '/' + (await api(path, full)).id, full])
  }

  const folder = join(env.HAMSTER_MEDIA_ROOT, 'Old collection')
  const aged = new Date(Date.now() - 40 * 86_400_000)
  for (const file of Object.values(files)) {
    const path = join(folder, file)
    await mkdir(dirname(path), { recursive: true })
    await writeFile(path, 'invented ' + file)
    await utimes(path, aged, aged)
  }
  await mkdir(join(folder, 'Linked'))
  await link(join(folder, files.first), join(folder, 'Linked/Stone.Relay.2010.mkv'))
  // Registered below, and proof that the storage is there.
  await mkdir(join(folder, 'Elsewhere'))
  await writeFile(join(folder, 'Elsewhere/Old Lantern.mkv'), 'x')
  // Still being copied.
  await writeFile(join(folder, 'Marble Static (2016).mkv'), 'half')
  // One folder for movies and shows.
  const root = (
    await db.query(
      `INSERT INTO root_folders(name,path,media_type,created_at) VALUES('Old collection',$1,NULL,now()) RETURNING id`,
      [folder]
    )
  ).rows[0].id
  const tree = async () => {
    const names = (await readdir(folder, { recursive: true })).sort()
    return Promise.all(
      names.map(async (name) => {
        const info = await stat(join(folder, name))
        return [name, info.ino, info.isFile() ? info.mtimeMs : 0]
      })
    )
  }
  const disk = await tree()

  // The library knows some of it: a wanted movie, one with a file and a requested show.
  const one = async (sql, values) => (await db.query(sql, values)).rows[0]
  const profile = async (media) =>
    (await one("SELECT id FROM quality_profiles WHERE media_type=$1 AND name='HD-1080p'", [media])).id
  await db.query("UPDATE quality_profiles SET upgrade_allowed=true WHERE media_type='movies'")
  const wanted = (
    await one(
      `INSERT INTO movies(title,year,tmdb_id,requested,monitored,has_file,root_folder_id,quality_profile_id,created_at)
       VALUES('Winter Cipher',2005,'910007',true,true,false,$1,$2,now()) RETURNING id`,
      [root, await profile('movies')]
    )
  ).id
  const taken = (
    await one(
      `INSERT INTO movies(title,year,tmdb_id,requested,monitored,has_file,root_folder_id,created_at)
       VALUES('Old Lantern',1990,'910008',true,false,true,$1,now()) RETURNING id`,
      [root]
    )
  ).id
  await db.query(
    `INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) VALUES($1,'Elsewhere/Old Lantern.mkv',1,now())`,
    [taken]
  )
  const choir = (
    await one(
      `INSERT INTO tv_shows(title,year,tmdb_id,requested,monitored,root_folder_id,quality_profile_id,created_at)
       VALUES('Granite Choir',2008,'920002',true,true,$1,$2,now()) RETURNING id`,
      [root, await profile('tv')]
    )
  ).id
  const season = (
    await one(
      `INSERT INTO seasons(tv_show_id,season_number,requested,created_at) VALUES($1,1,true,now()) RETURNING id`,
      [choir]
    )
  ).id
  await db.query(
    `INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,air_date,requested,has_file,created_at)
     SELECT $1,$2,1,n,'Verse '||n,('2008-02-0'||n)::date,true,false,now() FROM generate_series(1,2) n`,
    [choir, season]
  )
  await db.query(
    `INSERT INTO unmatched_files(root_folder_id,relative_path,file_name,media_type,created_at) VALUES($1,$2,'file','movies',now())`,
    [root, files.clear]
  )

  let { revision: rules } = await api('automation')
  const mode = async (name) => {
    const body = { revision: rules, confirmAutomatic: name === 'automatic' }
    body.rules = Object.fromEntries(
      ['movies', 'tvshows', 'albums', 'books'].map((key) => [
        key,
        { mode: name, upgrades: name === 'automatic' && key === 'movies' },
      ])
    )
    ;({ revision: rules } = await api('automation', body, 'PUT'))
  }
  const tables = ['movies', 'tv_shows', 'seasons', 'episodes', 'movie_files', 'episode_files']
  tables.push('downloads', 'unmatched_files')
  const library = async (without = []) => {
    const found = {}
    for (const table of tables) {
      const { rows } = await db.query(`SELECT to_jsonb(t) AS row FROM ${table} t ORDER BY t.id::text`)
      found[table] = rows.map(({ row }) => {
        for (const key of ['updated_at', ...without]) delete row[key]
        return row
      })
    }
    return found
  }
  const at = 'imports/folders'
  const settle = async (id, phase) => {
    for (let i = 0; ; i++) {
      const check = await api(`${at}/${id}`)
      if (check.phase === phase) return check
      assert.ok(!check.interrupted || i < 5, 'Interrupted: ' + check.error)
      assert.ok(i < 600, `Still ${check.phase} instead of ${phase}`)
      await sleep(50)
    }
  }
  const begin = async (phase = 'review') => settle((await api(at, { rootId: root })).id, phase)
  const line = (check, path) => check.files.find((file) => file.path === path)
  const facts = (check, path) => {
    const { state, reason, selected } = line(check, path)
    return [state, reason, selected].join(' ')
  }
  const patch = (check, path, body, expected = 200) =>
    api(`${at}/${check.id}/${path}`, body, 'PATCH', expected)
  const tick = async (check, path, selected = true, expected = 200) => {
    await patch(check, 'files', { ids: [line(check, path).id], selected }, expected)
    return api(`${at}/${check.id}`)
  }
  const searchAll = async (itemIds, expected = 200) => {
    await api('missing/search-all', { itemIds }, 'POST', expected)
    for (let i = 0; (await api('missing/search-all')).running; i++) {
      assert.ok(i < 300, 'The search did not finish')
      await sleep(100)
    }
  }

  const key = (on) =>
    on
      ? db.query(`INSERT INTO app_settings(key,value,created_at) VALUES('tmdbApiKey','"fixture"',now())`)
      : db.query("DELETE FROM app_settings WHERE key='tmdbApiKey'")
  const paused = async (id) => {
    for (let i = 0; ; i++) {
      const now = await api(`${at}/${id}`)
      if (now.interrupted) return now
      assert.ok(i < 400 && ['scanning', 'adding'].includes(now.phase), 'Did not pause: ' + now.phase)
      await sleep(50)
    }
  }
  try {
    await key(false)
    await key(true)
    await mode('automatic')
    const before = await library()

    // Only administrators, and only folders for movies and shows.
    await api(at, undefined, 'GET', 403, viewer.token)
    await api(at, { rootId: root }, 'POST', 403, viewer.token)
    const music = await one("SELECT id FROM root_folders WHERE media_type='music' LIMIT 1")
    await api(at, { rootId: music.id }, 'POST', 404)

    // A preview. TMDB fails for one title, which stays open and does not stop the rest.
    broken = 'Harbor Sparks'
    let check = await begin()
    assert.equal(facts(check, files.retry), 'choice not_looked_up false')
    assert.ok(check.titles.find((title) => title.name === 'Harbor Sparks').error)
    broken = ''
    await api(`${at}/${check.id}/continue`, {})
    check = await settle(check.id, 'review')
    const expected = {
      clear: 'ready  true',
      several: 'choice several false',
      noYear: 'choice no_year false',
      sharp: 'choice duplicate false',
      small: 'choice duplicate false',
      // Automatic upgrades are on for movies, and this one is followed.
      wanted: 'choice upgrades false',
      taken: 'out has_file false',
      retry: 'ready  true',
      unknown: 'choice no_match false',
      e1: 'ready  true',
      e2: 'choice duplicate false',
      e2again: 'choice duplicate false',
      guessed: 'choice guessed_number false',
      double: 'choice several_episodes false',
      special: 'ready  true',
      beyond: 'choice not_in_guide false',
      old: 'ready  true',
    }
    for (const [name, state] of Object.entries(expected))
      assert.equal(facts(check, files[name]), state, name)
    assert.deepEqual(
      [files.first, 'Linked/Stone.Relay.2010.mkv'].map((path) => facts(check, path)).sort(),
      ['out same_file false', 'ready  true']
    )
    assert.equal(facts(check, 'Marble Static (2016).mkv'), 'out settling false')
    const special = line(check, files.special)
    assert.deepEqual([special.season, special.episodes, special.episodeTitle], [0, [1], 'Bonus'])
    assert.deepEqual(await library(), before, 'A check must not change the library')
    // TMDB sees titles, never paths.
    assert.ok(asked.length > 10)
    for (const text of asked) assert.doesNotMatch(text, /[/\\]|\.mkv|1080p|480p/)

    // Answers.
    const titleOf = (path) => check.titles.find((title) => title.id === line(check, path).titleId)
    const choose = async (path, title, expected = 200) => {
      await patch(check, 'titles/' + titleOf(path).id, title, expected)
      check = await api(`${at}/${check.id}`)
    }
    assert.equal(titleOf(files.several).options.length, 2)
    await choose(files.several, { title: { title: 'No number' } }, 400)
    await choose(files.several, { title: titleOf(files.several).options[1] })
    assert.equal(facts(check, files.several), 'ready  true')
    await choose(files.noYear, { title: titleOf(files.noYear).options[0] })
    await choose(files.unknown, { title: null, leaveOut: true })
    assert.equal(facts(check, files.unknown), 'choice left_out false')
    check = await tick(check, files.small)
    check = await tick(check, files.sharp)
    assert.deepEqual([files.sharp, files.small].map((f) => line(check, f).selected), [true, false])
    check = await tick(check, files.e2)
    check = await tick(check, files.guessed)
    await tick(check, files.double, true, 409)
    await patch(check, 'files', { ids: [line(check, files.double).id], season: 2, episode: 2, selected: true })
    check = await api(`${at}/${check.id}`)
    assert.equal(line(check, files.double).episodeTitle, 'Swell')
    assert.equal(line(check, files.double).selected, true)
    // Ticking everything at once must not decide between duplicates.
    await patch(check, 'files', { ids: [files.e2, files.e2again].map((f) => line(check, f).id), selected: true })
    await tick(check, files.taken, true, 409)
    check = await tick(check, files.wanted)
    assert.equal(check.totals.upgrades, 1)
    check = await tick(check, files.wanted, false)
    check = await tick(check, files.wanted)
    assert.deepEqual(
      { ...check.totals, files: 0, open: 0 },
      { files: 0, open: 0, selected: 13, movies: 7, episodes: 6, newMovies: 6, newShows: 1, filled: 2,
        requested: 2, downloading: 0, upgrades: 1 }
    )
    assert.deepEqual(await library(), before, 'Choices must not change the library')

    // The library changed after the review was shown: nothing is added on old terms.
    await db.query("UPDATE movies SET has_file=true WHERE id=$1", [wanted])
    await api(`${at}/${check.id}/add`, { revision: check.revision }, 'POST', 409)
    await db.query("UPDATE movies SET has_file=false WHERE id=$1", [wanted])
    await api(`${at}/${check.id}/add`, { revision: 'old' }, 'POST', 409)
    await api(`${at}/${check.id}/undo`, {}, 'POST', 409)
    assert.deepEqual(await library(), before)

    // One file changes behind the review. The others are added, also when asked twice.
    await writeFile(join(folder, files.retry), 'another file')
    const again = { revision: check.revision }
    await Promise.all([1, 2].map(() => api(`${at}/${check.id}/add`, again)))
    // Titles are added in the order of their random IDs. After the last one nothing is left to pause.
    const { rows: order } = await db.query(
      'SELECT DISTINCT title_id AS id FROM folder_check_files WHERE id=ANY($1) ORDER BY 1',
      [check.files.filter((file) => file.selected).map((file) => file.id)]
    )
    if (order.at(-1).id !== line(check, files.retry).titleId) {
      const held = await paused(check.id)
      assert.deepEqual([held.offline, held.progress.failed], [false, 1])
      assert.match(held.error, /changed or disappeared after the preview/)
      await api(`${at}/${check.id}/continue`, {})
    }
    check = await settle(check.id, 'added')
    assert.equal(facts(check, files.retry), 'failed  false')
    assert.match(line(check, files.retry).detail, /Check the folder again/)
    assert.equal(check.files.filter((file) => file.state === 'added').length, 12)
    await utimes(join(folder, files.retry), aged, aged)
    const state = async (table, id) =>
      Object.values(await one(`SELECT requested,monitored,has_file FROM ${table} WHERE id=$1`, [id]))
    const idOf = async (table, tmdb) => (await one(`SELECT id FROM ${table} WHERE tmdb_id=$1`, [tmdb]))?.id
    const ashen = await idOf('movies', '910001')
    assert.deepEqual(await state('movies', ashen), [false, false, true])
    // Every import fulfils the request for its own file. Following stays as it was.
    assert.deepEqual(await state('movies', wanted), [false, true, true])
    assert.equal(await idOf('movies', '910009'), undefined, 'A failed file must not leave a title')
    assert.ok(await idOf('movies', '910003'))
    const tidal = await idOf('tv_shows', '920001')
    const row = await one('SELECT requested,monitored FROM tv_shows WHERE id=$1', [tidal])
    assert.deepEqual(row, { requested: false, monitored: false })
    const parts = async (id) =>
      (
        await db.query(
          `SELECT season_number||'x'||episode_number||CASE WHEN has_file THEN ' file' ELSE '' END||CASE WHEN requested THEN ' wanted' ELSE '' END AS t
           FROM episodes WHERE tv_show_id=$1 ORDER BY season_number,episode_number`,
          [id]
        )
      ).rows.map((r) => r.t)
    assert.deepEqual(await parts(tidal), ['0x1 file', '1x1 file', '1x2 file', '1x3', '1x4 file', '2x1', '2x2 file', '2x3'])
    assert.deepEqual(await parts(choir), ['1x1 file', '1x2 wanted'])
    const linked = await one(
      `SELECT f.date_added,f.relative_path FROM movie_files f WHERE f.movie_id=$1`,
      [ashen]
    )
    assert.equal(linked.relative_path, files.clear)
    assert.ok(Math.abs(linked.date_added - aged) < 2000, 'An old file must not count as new')
    const review = () =>
      one('SELECT status FROM unmatched_files WHERE root_folder_id=$1 AND relative_path=$2', [root, files.clear])
    assert.equal((await review()).status, 'matched')

    // Missing episodes and new titles are never searched. The earlier request still is.
    const { rows: fresh } = await db.query(
      `SELECT id FROM episodes WHERE tv_show_id=$1 UNION ALL SELECT id FROM movies WHERE root_folder_id=$2 AND id<>$3`,
      [tidal, root, wanted]
    )
    await searchAll(fresh.map((r) => r.id), 409)
    assert.deepEqual(sent, [])
    const { rows: verses } = await db.query('SELECT id FROM episodes WHERE tv_show_id=$1', [choir])
    await searchAll([...verses, ...fresh].map((r) => r.id))
    assert.deepEqual(sent, ['Granite.Choir.S01E02.1080p.WEB'])

    // Undo keeps what people used or changed since, and says why.
    const undoing = `${at}/${check.id}/undo`
    const untouched = await api(undoing)
    assert.deepEqual([untouched.files, untouched.wanted, untouched.stays], [12, 2, []])
    await api('movies/' + ashen, { monitored: true }, 'PUT')
    const quay = (await one('SELECT id FROM episodes WHERE tv_show_id=$1 AND season_number=1 AND episode_number=3', [tidal])).id
    const { id: person } = await one('SELECT id FROM users WHERE is_admin LIMIT 1')
    await db.query("INSERT INTO user_watched(user_id,kind,item_id) VALUES($1,'episode',$2)", [person, quay])
    await api(undoing, undefined, 'GET', 403, viewer.token)
    const preview = await api(undoing)
    assert.deepEqual(
      preview.stays.map((title) => [title.title, title.files, title.reasons]).sort(),
      [['Ashen Quay', 1, ['followed']], ['Tidal Row', 5, ['used']]]
    )
    assert.deepEqual([preview.remove, preview.restore, preview.files], [4, 2, 6])
    await confirmUndo(api, check.id, 2)
    await sleep(100)
    check = await settle(check.id, 'added')
    assert.equal(check.files.filter((file) => file.state === 'undone').length, 6)
    assert.deepEqual(await state('movies', ashen), [false, true, true])
    assert.equal((await parts(tidal)).filter((t) => t.includes('file')).length, 5)
    assert.deepEqual(await state('movies', wanted), [true, true, false])
    assert.deepEqual(await parts(choir), ['1x1 wanted', '1x2 wanted'])
    for (const id of ['910003', '910004', '910005', '910006']) assert.equal(await idOf('movies', id), undefined)
    // Without that later use, the rest can go too, and the library is what it was.
    await api('movies/' + ashen, { monitored: false }, 'PUT')
    await db.query('DELETE FROM user_watched WHERE item_id=$1', [quay])
    await confirmUndo(api, check.id)
    await sleep(100)
    check = await settle(check.id, 'added')
    assert.ok(check.files.every((file) => file.state !== 'added'))
    assert.equal((await review()).status, 'pending')
    const strip = ({ downloads: _, ...rest }) => rest
    assert.deepEqual(strip(await library()), strip(before), 'Undo must restore the library')
    assert.deepEqual((await tree()).map((f) => f.slice(0, 2)), disk.map((f) => f.slice(0, 2)))
    assert.equal(await readFile(join(folder, files.clear), 'utf8'), 'invented ' + files.clear)

    // A later check finds everything again. Lost storage keeps the rest for Continue.
    check = await begin()
    assert.equal(facts(check, files.retry), 'ready  true')
    await patch(check, 'files', { ids: check.files.map((f) => f.id), selected: false })
    check = await tick(check, files.clear)
    check = await tick(check, files.e1)
    assert.equal(check.totals.selected, 2)
    await rename(folder, folder + ' away')
    await api(`${at}/${check.id}/add`, { revision: check.revision }, 'POST', 503)
    await rename(folder + ' away', folder)
    // As a restart in the middle of an addition leaves it.
    await db.query("UPDATE folder_check_files SET state='queued' WHERE id=ANY($1)", [
      [files.clear, files.e1].map((path) => line(check, path).id),
    ])
    await db.query("UPDATE folder_checks SET phase='adding',added_at=now() WHERE id=$1", [check.id])
    assert.equal((await api(`${at}/${check.id}`)).interrupted, true)
    await api(at, { rootId: root }, 'POST', 409)
    await api(`${at}/${check.id}`, undefined, 'DELETE', 409)
    await api(`${at}/${check.id}/continue`, {})
    check = await settle(check.id, 'added')
    assert.equal(check.files.filter((file) => file.state === 'added').length, 2)

    // The next one leaves out what is there and adds an episode to the show it made.
    const next = await begin()
    assert.equal(line(next, files.clear), undefined)
    assert.equal(line(next, files.special).selected, true)
    await patch(next, 'files', { ids: next.files.map((f) => f.id), selected: false })
    const more = await tick(next, files.special)
    assert.deepEqual([more.totals.newShows, more.totals.filled], [0, 1])
    await api(`${at}/${next.id}/add`, { revision: more.revision })
    await settle(next.id, 'added')
    // The show now carries files of the later check, so the first undo leaves it alone.
    const stays = (await api(`${at}/${check.id}/undo`)).stays
    assert.deepEqual(stays.map((title) => [title.title, title.reasons]), [['Tidal Row', ['other_file']]])
    await confirmUndo(api, next.id)
    await sleep(100)
    await settle(next.id, 'added')
    await confirmUndo(api, check.id)
    await sleep(100)
    await settle(check.id, 'added')
    assert.deepEqual(strip(await library()), strip(before))
    assert.deepEqual(sent, ['Granite.Choir.S01E02.1080p.WEB'])
    const { checks } = await api(at)
    assert.equal(checks.filter((c) => c.root === 'Old collection').length, 3)

    // The storage goes away in the middle of a mixed addition. A stray copy of a waiting
    // file lies in the mount point.
    let batch = await begin()
    for (const path of [files.sharp, files.e2]) batch = await tick(batch, path)
    const chosen = batch.files.filter((file) => file.selected).map((file) => file.path)
    assert.ok(chosen.length >= 8)
    await db.query(`CREATE FUNCTION wait_for_test() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
      IF (SELECT count(*) FROM folder_check_files WHERE state='added')=3 THEN PERFORM pg_advisory_xact_lock(4242); END IF;
      RETURN NEW; END $$`)
    for (const table of ['movie_files', 'episode_files'])
      await db.query(`CREATE TRIGGER wait_for_test BEFORE INSERT ON ${table} FOR EACH ROW EXECUTE FUNCTION wait_for_test()`)
    const stray = async () => {
      await rename(folder, folder + ' away')
      for (const path of chosen) {
        await mkdir(dirname(join(folder, path)), { recursive: true })
        await writeFile(join(folder, path), 'invented ' + path)
        await utimes(join(folder, path), aged, aged)
      }
    }
    const back = async () => {
      await rm(folder, { recursive: true })
      await rename(folder + ' away', folder)
    }
    const waiting = async () => {
      const sql = "SELECT count(*)::int AS n FROM pg_locks WHERE locktype='advisory' AND NOT granted"
      for (let i = 0; !(await one(sql)).n; i++) {
        assert.ok(i < 200, 'The addition did not get to the fourth file')
        await sleep(50)
      }
    }
    const linkedNow = async () =>
      (
        await db.query(
          `SELECT relative_path FROM movie_files f JOIN movies m ON m.id=f.movie_id WHERE m.root_folder_id=$1
           UNION ALL SELECT relative_path FROM episode_files f JOIN tv_shows s ON s.id=f.tv_show_id WHERE s.root_folder_id=$1`,
          [root]
        )
      ).rows.map((r) => r.relative_path).sort()
    // Already while the folder is read: what was found stays, and strays do not join it.
    await db.query("UPDATE folder_checks SET phase='scanning',position=NULL WHERE id=$1", [batch.id])
    await stray()
    await writeFile(join(folder, 'Stray Only (2016).mkv'), 'stray')
    await api(`${at}/${batch.id}/continue`, {})
    assert.equal((await paused(batch.id)).offline, true)
    await back()
    await api(`${at}/${batch.id}/continue`, {})
    const resumed = await settle(batch.id, 'review')
    assert.deepEqual(resumed.files, batch.files)
    batch = resumed

    await db.query('SELECT pg_advisory_lock(4242)')
    await api(`${at}/${batch.id}/add`, { revision: batch.revision })
    await waiting()
    await stray()
    await db.query('SELECT pg_advisory_unlock(4242)')
    let stopped = await paused(batch.id)
    assert.equal(stopped.offline, true)
    assert.match(stopped.error, /probably not mounted/)
    // The fourth was read before the outage and saved after it: taken back before the commit.
    assert.deepEqual([stopped.progress.done, stopped.progress.queued], [3, chosen.length - 3])
    const half = await linkedNow()
    assert.equal(half.length, 4)
    await api(`${at}/${batch.id}/continue`, {})
    stopped = await paused(batch.id)
    assert.deepEqual([stopped.offline, stopped.progress.done], [true, 3])
    assert.deepEqual(await linkedNow(), half)
    assert.equal((await db.query("SELECT 1 FROM movies WHERE root_folder_id=$1 AND NOT has_file AND id<>$2", [root, wanted])).rowCount, 0)
    await back()
    await Promise.all([1, 2].map(() => api(`${at}/${batch.id}/continue`, {})))
    batch = await settle(batch.id, 'added')
    assert.deepEqual(batch.files.filter((f) => f.state === 'added').map((f) => f.path).sort(), chosen.toSorted())
    assert.deepEqual(await linkedNow(), [...chosen, 'Elsewhere/Old Lantern.mkv'].sort())
    await confirmUndo(api, batch.id)
    await sleep(100)
    await settle(batch.id, 'added')
    assert.deepEqual(strip(await library()), strip(before))

    // The first import into a new folder. No file of it is registered, so only the preview
    // can tell the share from a local folder with a file of the same name, size and date.
    const shelf = join(env.HAMSTER_MEDIA_ROOT, 'New shelf')
    const name = 'Marble Static (2016).mkv'
    const place = async (dir) => {
      await mkdir(dir)
      await writeFile(join(dir, name), 'new')
      await utimes(join(dir, name), aged, aged)
    }
    const disconnect = async () => {
      await rename(shelf, shelf + ' away')
      await place(shelf)
    }
    const reconnect = async () => {
      await rm(shelf, { recursive: true })
      await rename(shelf + ' away', shelf)
    }
    await place(shelf)
    const bare = await one(
      `INSERT INTO root_folders(name,path,media_type,created_at) VALUES('New shelf',$1,'movies',now()) RETURNING id`,
      [shelf]
    )
    const nothing = async () => {
      const { rows } = await db.query('SELECT 1 FROM movies WHERE root_folder_id=$1', [bare.id])
      assert.equal(rows.length, 0, 'A replacement must not be linked, nor its title added')
    }
    let first = await settle((await api(at, { rootId: bare.id })).id, 'review')
    assert.deepEqual([first.unproven, batch.unproven], [true, false])
    const add = (body, status = 200) =>
      api(`${at}/${first.id}/add`, { revision: first.revision, ...body }, 'POST', status)
    await add({}, 422)
    // Disconnected before the confirmation.
    await disconnect()
    await add({ mounted: true }, 503)
    await nothing()
    await reconnect()
    // Disconnected during the very first link, after its file was read.
    await db.query(`CREATE OR REPLACE FUNCTION wait_for_test() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
      PERFORM pg_advisory_xact_lock(4242); RETURN NEW; END $$`)
    await db.query('SELECT pg_advisory_lock(4242)')
    await add({ mounted: true })
    await waiting()
    await disconnect()
    await db.query('SELECT pg_advisory_unlock(4242)')
    for (let i = 0; i < 2; i++) {
      const now = await paused(first.id)
      assert.deepEqual([now.offline, now.progress.added, now.progress.queued], [true, 0, 1])
      await nothing()
      await api(`${at}/${first.id}/continue`, {})
    }
    await paused(first.id)
    // The same storage again: one title and one link, without a marker in the folder.
    await reconnect()
    await Promise.all([1, 2].map(() => api(`${at}/${first.id}/continue`, {})))
    first = await settle(first.id, 'added')
    const links = 'SELECT f.relative_path FROM movies m JOIN movie_files f ON f.movie_id=m.id WHERE m.root_folder_id=$1'
    assert.deepEqual((await db.query(links, [bare.id])).rows, [{ relative_path: name }])
    assert.deepEqual(await readdir(shelf), [name])
    const undoFirst = async () => {
      await confirmUndo(api, first.id)
      await sleep(100)
      first = await settle(first.id, 'added')
      await nothing()
    }
    await undoFirst()
    // The file is replaced for good: only a new preview can add the new one.
    first = await settle((await api(at, { rootId: bare.id })).id, 'review')
    await db.query('SELECT pg_advisory_lock(4242)')
    await add({ mounted: true })
    await waiting()
    await disconnect()
    await rm(shelf + ' away', { recursive: true })
    await db.query('SELECT pg_advisory_unlock(4242)')
    await paused(first.id)
    await undoFirst()
    first = await settle((await api(at, { rootId: bare.id })).id, 'review')
    await add({ mounted: true })
    first = await settle(first.id, 'added')
    assert.equal((await db.query(links, [bare.id])).rowCount, 1)
    await undoFirst()
    await db.query('DROP FUNCTION wait_for_test() CASCADE')
    await db.query('DELETE FROM root_folders WHERE id=$1', [bare.id])
    await rm(shelf, { recursive: true })
    assert.deepEqual(strip(await library()), strip(before))

    // Without a TMDB key only exact titles of the library match.
    await key(false)
    const alone = await begin()
    assert.equal(facts(alone, files.old), 'ready  true')
    assert.equal(facts(alone, files.clear), 'choice no_key false')
    await api(`${at}/${alone.id}`, undefined, 'DELETE')
    await mode('manual')
    for (const [path, body] of connections) await api(path, { ...body, enabled: false }, 'PUT')
  } finally {
    mock.close()
  }
  console.log('Passed checking, adding and undoing a mixed folder without a download or a changed file')
}
