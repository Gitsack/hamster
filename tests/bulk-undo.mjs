// Undoing a folder addition while people already use what it added. A member and an
// administrator act through the API of a running server, with invented files and a mock
// indexer and download client that must not hear anything. Called by fresh.mjs.
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { mkdir, readdir, rm, stat, utimes, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

const movie = (name, year) => `${name} (${year})/${name.replaceAll(' ', '.')}.${year}.720p.mkv`
const episode = (name, year, code) => `${name} (${year})/${name} ${code}.mkv`
const files = {
  played: movie('Ashen Quay', 2012),
  finished: movie('Harbor Sparks', 2019),
  saved: movie('Cobalt Row', 2001),
  asked: movie('Low Meadow', 2007),
  unlinked: movie('Stone Relay', 2010),
  // Nobody touches these three. The first was wanted before, the others are new.
  wanted: movie('Winter Cipher', 2005),
  calm: movie('Marble Static', 2016),
  calmShow: episode('Quiet Ferry', 2003, 'S01E01'),
  watched1: episode('Tidal Row', 2014, 'S01E01'),
  watched2: episode('Tidal Row', 2014, 'S01E02'),
  cancelled: episode('Granite Choir', 2008, 'S01E01'),
  askedShow: episode('Slate Harbor', 2011, 'S01E01'),
  followed: episode('Copper Vale', 2017, 'S01E01'),
}

export async function checkBulkUndo(api, db, env, viewer) {
  const member = (path, body, method, expected) => api(path, body, method, expected, viewer.token)
  const { user: person } = viewer
  const heard = []
  const names = Object.values(files).map((path) =>
    path.split('/').pop().replace('720p.mkv', '2160p.BluRay')
  )
  const mock = createServer((req, res) => {
    heard.push(req.method + ' ' + req.url)
    if (req.method === 'POST')
      res.end(JSON.stringify({ status: true, nzo_ids: ['undo-' + heard.length] }))
    else if (req.url.startsWith('/file')) res.end('<nzb/>')
    else
      res.end(
        `<rss><channel>${names.map((name) => `<item><title>${name}</title><enclosure length="123" url="/file"/></item>`).join('')}</channel></rss>`
      )
  }).listen(0, '127.0.0.1')
  await once(mock, 'listening')
  const { port } = mock.address()
  const connections = []
  for (const [path, body] of [
    ['indexers', { name: 'Undo source', url: 'http://127.0.0.1:' + port }],
    ['downloadclients', { name: 'Undo client', type: 'sabnzbd', host: '127.0.0.1', port }],
  ]) {
    const full = { ...body, apiKey: 'fixture', priority: 0, enabled: true }
    connections.push([path + '/' + (await api(path, full)).id, full])
  }
  const automatic = async (on) => {
    const { revision } = await api('automation')
    const rule = { mode: on ? 'automatic' : 'manual', upgrades: false }
    const rules = { movies: rule, tvshows: rule, albums: rule, books: rule }
    await api('automation', { revision, rules, confirmAutomatic: on }, 'PUT')
  }

  const folder = join(env.HAMSTER_MEDIA_ROOT, 'Shared shelf')
  const aged = new Date(Date.now() - 40 * 86_400_000)
  const place = async (path, text = 'invented ' + path) => {
    await mkdir(dirname(join(folder, path)), { recursive: true })
    await writeFile(join(folder, path), text)
    await utimes(join(folder, path), aged, aged)
  }
  const other = 'Elsewhere/Stone Relay again.mkv'
  for (const path of [...Object.values(files), 'Elsewhere/Old Lantern.mkv', other])
    await place(path)
  const tree = async () =>
    Promise.all(
      (await readdir(folder, { recursive: true })).sort().map(async (name) => {
        const info = await stat(join(folder, name))
        return [name, info.ino, info.size, info.isFile() && info.mtimeMs].join('|')
      })
    )
  const disk = await tree()

  const one = async (sql, values) => (await db.query(sql, values)).rows[0]
  const idOf = async (table, title) =>
    (await one(`SELECT id FROM ${table} WHERE title=$1 AND root_folder_id=$2`, [title, root]))?.id
  const { id: root } = await one(
    `INSERT INTO root_folders(name,path,media_type,created_at) VALUES('Shared shelf',$1,NULL,now()) RETURNING id`,
    [folder]
  )
  // The library before: a link of its own, a wanted movie and a show with two wanted seasons.
  await db.query("DELETE FROM movies WHERE tmdb_id LIKE '9100%'")
  await db.query("DELETE FROM tv_shows WHERE tmdb_id LIKE '9200%'")
  await db.query('DELETE FROM recommendation_feedback WHERE user_id=$1', [person.id])
  await db.query(
    `WITH m AS (INSERT INTO movies(title,year,tmdb_id,requested,has_file,root_folder_id,created_at)
       VALUES('Old Lantern',1990,'910008',false,true,$1,now()) RETURNING id)
     INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) SELECT id,'Elsewhere/Old Lantern.mkv',1,now() FROM m`,
    [root]
  )
  await db.query(
    `INSERT INTO movies(title,year,tmdb_id,requested,has_file,root_folder_id,created_at)
     VALUES('Winter Cipher',2005,'910007',true,false,$1,now())`,
    [root]
  )
  await db.query(
    `WITH t AS (INSERT INTO tv_shows(title,year,tmdb_id,requested,root_folder_id,created_at)
       VALUES('Granite Choir',2008,'920002',true,$1,now()) RETURNING id),
     s AS (INSERT INTO seasons(tv_show_id,season_number,requested,created_at)
       SELECT id,n,true,now() FROM t,generate_series(1,2) n RETURNING id,tv_show_id,season_number)
     INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,air_date,requested,has_file,created_at)
     SELECT tv_show_id,id,season_number,n,'Verse '||n,'2008-02-01',true,false,now() FROM s,generate_series(1,2) n`,
    [root]
  )
  await db.query(
    `INSERT INTO app_settings(key,value,created_at) VALUES('tmdbApiKey','"fixture"',now()) ON CONFLICT(key) DO NOTHING`
  )
  const details = (title) => ({ title, year: 2016, posterUrl: null, genres: [] })
  const save = (target, title) => member('watchlist/' + target, details(title), 'PUT', 204)
  // Saved before the addition: no reason to keep the title, and it must stay saved.
  await save('movie/910010', 'Marble Static')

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
  // Titles are added in the order of random IDs. After the last one nothing is left to pause.
  const stopped = async (id) => {
    for (let i = 0; ; i++) {
      const now = await api(`${at}/${id}`)
      if (now.interrupted || now.phase === 'added') return now
      assert.ok(i < 400, 'Did not pause: ' + now.phase)
      await sleep(50)
    }
  }
  const begin = async () => {
    const check = await settle((await api(at, { rootId: root })).id, 'review')
    await api(`${at}/${check.id}/add`, { revision: check.revision, mounted: true })
    return check
  }
  const undo = async (check, times = 1) => {
    await Promise.all(Array.from({ length: times }, () => api(`${at}/${check.id}/undo`, {})))
    await sleep(100)
    return settle(check.id, 'added')
  }
  const stays = async (check) => {
    const preview = await api(`${at}/${check.id}/undo`)
    const text = JSON.stringify(preview)
    for (const secret of [person.id, viewer.email, person.fullName].filter(Boolean))
      assert.ok(!text.includes(secret), 'Undo must not say who used a title')
    return Object.fromEntries(preview.stays.map((title) => [title.title, title.reasons.join(' ')]))
  }
  const fileOf = async (path) =>
    await one(
      `SELECT id,movie_id AS item FROM movie_files WHERE relative_path=$1
         UNION ALL SELECT id,episode_id FROM episode_files WHERE relative_path=$1`,
      [path]
    )
  const play = async (path, start, kind = 'movie', expected = 204) => {
    const { id } = await fileOf(path)
    const body = { userId: person.id, kind, id, start, duration: 6000, transcode: false }
    await member('user/resume', body, 'PUT', expected)
  }
  const mark = (kind, ids, expected = 204) =>
    member('user/watched', { userId: person.id, kind, ids, watched: true }, 'PUT', expected)
  const mine = async () => ({
    positions: (await member('user/resume')).map((row) => row.title + ' ' + row.start).sort(),
    movies: (await member('user/watched')).movies.length,
    saved: (await member('me/watchlist')).items.map((row) => row.title + ' ' + row.status).sort(),
    requests: (await member('me/requests')).items.map((row) => row.title + ' ' + row.status).sort(),
  })
  const linked = async () =>
    (
      await db.query(
        `SELECT relative_path FROM movie_files f JOIN movies m ON m.id=f.movie_id WHERE m.root_folder_id=$1
         UNION ALL SELECT relative_path FROM episode_files f JOIN tv_shows s ON s.id=f.tv_show_id WHERE s.root_folder_id=$1`,
        [root]
      )
    ).rows
      .map((row) => row.relative_path)
      .sort()
  const wantedNow = async () =>
    (
      await db.query(
        `SELECT title FROM movies WHERE root_folder_id=$1 AND requested UNION ALL
         SELECT s.title||' '||e.season_number||'x'||e.episode_number FROM episodes e JOIN tv_shows s ON s.id=e.tv_show_id
         WHERE s.root_folder_id=$1 AND e.requested`,
        [root]
      )
    ).rows
      .map((row) => row.title)
      .sort()

  // A member saves while the administrator undoes. Triggers stop one of the two halfway, so
  // each order is certain. An answer of 204 is a promise: the title and the save stay. When
  // the undo was first, the answer says so and nothing of the save is left.
  async function checkTurns() {
    const clean = await mine()
    const send = async (path, body) => {
      const response = await fetch(`http://${env.BIND_ADDR}/api/v1/${path}`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + viewer.token },
        body: JSON.stringify({ userId: person.id, ...body }),
      })
      return { status: response.status, text: await response.text() }
    }
    const writes = {
      position: (kind, file) =>
        send('user/resume', { kind, id: file.id, start: 640, duration: 6000, transcode: false }),
      finish: (kind, file) =>
        send('user/resume', { kind, id: file.id, start: 5950, duration: 6000, transcode: false }),
      mark: (kind, file) => send('user/watched', { kind, ids: [file.item], watched: true }),
    }
    const traces = async (file) =>
      (
        await one(
          `SELECT (SELECT count(*) FROM user_watched WHERE item_id=$2)+(SELECT count(*) FROM users u,
             jsonb_array_elements(coalesce(u.preferences->'resume','[]')) m WHERE m->>'id'=$1)::int AS n`,
          [file.id, file.item]
        )
      ).n
    const forget = async (file) => {
      await db.query('DELETE FROM user_watched WHERE item_id=$1', [file.item])
      await db.query(
        `UPDATE users SET preferences=jsonb_set(preferences,'{resume}',(SELECT coalesce(jsonb_agg(m),'[]')
           FROM jsonb_array_elements(preferences->'resume') m WHERE m->>'id'<>$2)) WHERE id=$1`,
        [person.id, file.id]
      )
    }
    const reached = async (what) => {
      const sql =
        "SELECT count(*)::int AS n FROM pg_locks WHERE locktype='advisory' AND objid=$1 AND NOT granted"
      for (let i = 0; !(await one(sql, [4244])).n; i++) {
        assert.ok(i < 200, 'Did not get to ' + what)
        await sleep(25)
      }
    }
    await db.query(`CREATE FUNCTION stop_halfway() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
      PERFORM pg_advisory_xact_lock(4244); IF TG_OP='DELETE' THEN RETURN OLD; END IF; RETURN NEW; END $$`)
    const hold = async (table, event, when, act) => {
      await db.query(`CREATE TRIGGER stop_halfway BEFORE ${event} ON ${table} FOR EACH ROW
        ${when} EXECUTE FUNCTION stop_halfway()`)
      await db.query('SELECT pg_advisory_lock(4244)')
      try {
        return await act()
      } finally {
        await db.query('SELECT pg_advisory_unlock(4244)')
      }
    }
    const targets = [
      ['movie', files.calm, 'Marble Static'],
      ['episode', files.calmShow, 'Quiet Ferry'],
    ]
    let batch
    const start = async () => {
      if (batch) await undo(batch)
      batch = await settle((await begin()).id, 'added')
    }
    for (const [kind, path, title] of targets)
      for (const [name, write] of Object.entries(writes)) {
        const label = `${kind} ${name}`
        // The save was first and the undo comes in between.
        await start()
        let file = await fileOf(path)
        const [table, event] =
          name === 'position' ? ['users', 'UPDATE'] : ['user_watched', 'INSERT']
        let answer = await hold(table, event, '', async () => {
          const pending = write(kind, file)
          await reached('the save')
          await api(`${at}/${batch.id}/undo`, {})
          // Long enough to finish if nothing holds it back.
          await sleep(500)
          return { pending }
        })
        answer = await answer.pending
        await db.query(`DROP TRIGGER stop_halfway ON ${table}`)
        await sleep(100)
        batch = await settle(batch.id, 'added')
        assert.equal(answer.status, 204, label + ' before the undo: ' + answer.text)
        assert.equal(
          (await fileOf(path))?.id,
          file.id,
          label + ' was confirmed, so the title must stay'
        )
        assert.equal(Number(await traces(file)), 1, label + ' was confirmed and must be kept')
        assert.equal((await stays(batch))[title], 'used', label)
        await forget(file)

        // The undo was first and the save comes in between.
        await start()
        file = await fileOf(path)
        const files_ = kind === 'movie' ? 'movie_files' : 'episode_files'
        answer = await hold(files_, 'DELETE', `WHEN (OLD.id='${file.id}')`, async () => {
          await api(`${at}/${batch.id}/undo`, {})
          await reached('the undo')
          const pending = write(kind, file)
          await sleep(300)
          return { pending }
        })
        answer = await answer.pending
        await db.query(`DROP TRIGGER stop_halfway ON ${files_}`)
        await sleep(100)
        batch = await settle(batch.id, 'added')
        assert.equal(answer.status, 404, label + ' after the undo: ' + answer.text)
        assert.match(
          JSON.parse(answer.text || '{}').error ?? '',
          /no longer in the library.*Nothing was saved/
        )
        assert.equal(await fileOf(path), undefined, label + ' was refused, so the undo goes on')
        assert.equal(Number(await traces(file)), 0, label + ' was refused and must leave nothing')
        await forget(file)
      }
    // A title from before the addition only loses its file. It can still be marked.
    await start()
    const file = await fileOf(files.wanted)
    batch = await undo(batch)
    assert.equal((await writes.position('movie', file)).status, 404)
    assert.equal((await writes.mark('movie', file)).status, 204)
    // One of several is gone: all or nothing, so no mark is lost unnoticed.
    const several = { kind: 'movie', ids: [file.item, person.id], watched: true }
    assert.equal((await send('user/watched', several)).status, 404)
    await forget(file)
    await db.query('DROP FUNCTION stop_halfway() CASCADE')
    assert.deepEqual(await mine(), clean)
  }

  try {
    let check = await settle((await begin()).id, 'added')
    assert.equal(
      check.files.filter((file) => file.state === 'added').length,
      Object.keys(files).length
    )
    assert.deepEqual(await stays(check), {})
    // Members neither see nor start an undo.
    await member(`${at}/${check.id}/undo`, undefined, 'GET', 403)
    await member(`${at}/${check.id}/undo`, {}, 'POST', 403)

    // The member plays, finishes, marks, saves and asks.
    await play(files.played, 300)
    await play(files.finished, 5900)
    await mark('episode', [(await fileOf(files.watched2)).item])
    await save('movie/910005', 'Cobalt Row')
    await save('movie/910004', 'Low Meadow')
    await member('me/requests/movie/910004', {}, 'PUT', 204)
    await save('tv/920003', 'Slate Harbor')
    await member('me/requests/tv/920003', { season: 2 }, 'PUT', 204)
    // The administrator links another file, follows a show and cancels a season.
    const relay = await fileOf(files.unlinked)
    await api(`movies/${relay.item}/file`, { mode: 'unlink', fileIds: [relay.id] }, 'DELETE')
    const { token } = await api('imports/preview', {
      source: other,
      kind: 'movie',
      targetId: relay.item,
      rootId: root,
      linkInPlace: true,
    })
    await api('imports/confirm', { token })
    await api(`tvshows/${await idOf('tv_shows', 'Copper Vale')}/future`, { enabled: true }, 'PUT')
    const choir = await idOf('tv_shows', 'Granite Choir')
    await api(`tvshows/${choir}/season/1/request`, { requested: false })

    const used = await mine()
    assert.deepEqual(used.requests, ['Low Meadow available', 'Slate Harbor pending'])
    const reasons = await stays(check)
    assert.deepEqual(reasons, {
      'Ashen Quay': 'used',
      'Harbor Sparks': 'used',
      'Tidal Row': 'used',
      'Cobalt Row': 'used',
      'Low Meadow': 'requested',
      'Slate Harbor': 'requested',
      'Stone Relay': 'file_changed other_file',
      'Copper Vale': 'followed',
      'Granite Choir': 'unrequested',
    })
    await automatic(true)
    heard.length = 0
    check = await undo(check, 3)
    assert.equal(check.files.filter((file) => file.state === 'undone').length, 3)
    assert.ok(check.undoneAt)
    const left = [...Object.values(files), 'Elsewhere/Old Lantern.mkv', other].filter(
      (path) => ![files.calm, files.calmShow, files.wanted, files.unlinked].includes(path)
    )
    assert.deepEqual(await linked(), left.sort())
    // Saved before the addition, so this one is only saved again.
    assert.ok(used.saved.includes('Marble Static available'))
    used.saved = used.saved.map((text) =>
      text.replace('Marble Static available', 'Marble Static saved')
    )
    assert.deepEqual(await mine(), used, 'Everything the member did must survive')
    assert.deepEqual(await wantedNow(), ['Granite Choir 2x1', 'Granite Choir 2x2', 'Winter Cipher'])
    assert.equal(await idOf('movies', 'Marble Static'), undefined)
    assert.equal(await idOf('tv_shows', 'Quiet Ferry'), undefined)
    // Asking again changes nothing and still gives the reasons.
    assert.deepEqual(await stays(check), reasons)
    check = await undo(check)
    assert.deepEqual(await linked(), left)
    assert.deepEqual(await mine(), used)
    assert.deepEqual(heard, [], 'Undo itself must not search or download')
    assert.deepEqual(await tree(), disk)
    await automatic(false)

    // People act while a title is being undone. The undo waits before its records go.
    let partial = await begin()
    partial = await settle(partial.id, 'added')
    await db.query(`CREATE FUNCTION wait_for_undo() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
      PERFORM pg_advisory_xact_lock(4243); RETURN OLD; END $$`)
    await db.query(
      `CREATE TRIGGER wait_for_undo BEFORE DELETE ON movie_files FOR EACH ROW
       WHEN (OLD.relative_path LIKE '%Marble%') EXECUTE FUNCTION wait_for_undo()`
    )
    const held = async (act) => {
      await db.query('SELECT pg_advisory_lock(4243)')
      try {
        await api(`${at}/${partial.id}/undo`, {})
        for (let i = 0; ; i++) {
          const { n } = await one(
            "SELECT count(*)::int AS n FROM pg_locks WHERE locktype='advisory' AND NOT granted"
          )
          if (n) break
          assert.ok(i < 200, 'The undo did not get to the movie')
          await sleep(50)
        }
        await act()
      } finally {
        await db.query('SELECT pg_advisory_unlock(4243)')
      }
      await sleep(100)
      partial = await settle(partial.id, 'added')
    }
    const calm = await fileOf(files.calm)
    const kept = async (reason) => {
      assert.equal(
        (await fileOf(files.calm))?.id,
        calm.id,
        'Use in the meantime must keep the title'
      )
      assert.deepEqual(await stays(partial), { 'Marble Static': reason })
    }
    await held(() => member('me/requests/movie/910010', {}, 'PUT', 204))
    await kept('requested')
    await member('me/requests/movie/910010', undefined, 'DELETE', 204)
    await kept('used')
    await db.query('DELETE FROM recommendation_feedback WHERE user_id=$1 AND external_id=$2', [
      person.id,
      '910010',
    ])
    used.saved = used.saved.filter((text) => !text.startsWith('Marble Static'))
    // An administrator's change waits for the undo, and then finds no title.
    let late
    await held(async () => {
      late = Promise.allSettled([api('movies/' + calm.item, { monitored: true }, 'PUT')])
      await sleep(200)
    })
    assert.equal((await late)[0].status, 'rejected')
    assert.equal(await fileOf(files.calm), undefined)
    assert.deepEqual(await mine(), used)
    await db.query('DROP FUNCTION wait_for_undo() CASCADE')

    await checkTurns()

    // Marking a season holds its episodes in any order. The undo must step back, not break
    // off, and must not make the mark fail. Here the mark holds the last episode first.
    partial = await settle((await begin()).id, 'added')
    const [first, final] = (
      await db.query('SELECT id FROM episodes WHERE tv_show_id=$1 ORDER BY id', [
        await idOf('tv_shows', 'Quiet Ferry'),
      ])
    ).rows
      .map((row) => row.id)
      .filter((_, i, all) => i === 0 || i === all.length - 1)
    const watch = "INSERT INTO user_watched(user_id,kind,item_id) VALUES($1,'episode',$2)"
    await db.query('BEGIN')
    await db.query(watch, [person.id, final])
    await api(`${at}/${partial.id}/undo`, {})
    // Longer than PostgreSQL waits before it ends a deadlock.
    await sleep(1500)
    await db.query(watch, [person.id, first])
    await db.query('COMMIT')
    partial = await settle(partial.id, 'added')
    assert.deepEqual(await stays(partial), { 'Quiet Ferry': 'used' })
    await db.query('DELETE FROM user_watched WHERE item_id=ANY($1)', [[first, final]])
    partial = await undo(partial)
    assert.equal(await idOf('tv_shows', 'Quiet Ferry'), undefined)

    // Half an addition, used and then undone. An interrupted undo goes on where it stopped.
    const waiting = await settle((await api(at, { rootId: root })).id, 'review')
    await place(files.wanted, 'another file')
    await api(`${at}/${waiting.id}/add`, { revision: waiting.revision })
    if ((await stopped(waiting.id)).interrupted) await api(`${at}/${waiting.id}/continue`, {})
    let last = await settle(waiting.id, 'added')
    assert.equal(last.files.filter((file) => file.state === 'failed').length, 1)
    await play(files.calmShow, 700, 'episode')
    const before = await linked()
    await db.query("UPDATE folder_checks SET phase='undoing' WHERE id=$1", [last.id])
    assert.equal((await api(`${at}/${last.id}`)).interrupted, true)
    await Promise.all([1, 2].map(() => api(`${at}/${last.id}/continue`, {})))
    last = await settle(last.id, 'added')
    assert.deepEqual(await stays(last), { 'Quiet Ferry': 'used' })
    assert.deepEqual(
      await linked(),
      before.filter((path) => path !== files.calm)
    )
    assert.equal(heard.length, 0)
    for (const [path, body] of connections) await api(path, { ...body, enabled: false }, 'PUT')
  } finally {
    mock.close()
    await db.query('ROLLBACK')
    await db.query('DROP FUNCTION IF EXISTS wait_for_undo(), stop_halfway() CASCADE')
    await db.query("DELETE FROM app_settings WHERE key='tmdbApiKey'")
    await db.query('DELETE FROM recommendation_feedback WHERE user_id=$1', [person.id])
    await rm(folder, { recursive: true })
  }
  console.log('Passed undoing an addition that a member and an administrator already used')
}
