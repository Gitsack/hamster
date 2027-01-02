// Undoing a folder addition while people already use what it added. A member and an
// administrator act through the API of a running server, with invented files and a mock
// indexer and download client that must not hear anything. Called by fresh.mjs.
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { mkdir, readdir, rename, rm, stat, utimes, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { confirmUndo } from './undo-preview.mjs'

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

export async function checkBulkUndo(api, db, env, viewer, admin) {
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
    await confirmUndo(api, check.id, times)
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
    const ask = async (path, body, method = 'PUT', token = viewer.token) => {
      const response = await fetch(`http://${env.BIND_ADDR}/api/v1/${path}`, {
        method,
        headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + token },
        body: body && JSON.stringify(body),
      })
      return { status: response.status, text: await response.text() }
    }
    const send = (path, body) => ask(path, { userId: person.id, ...body })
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
    // Before a change, or with `last` only at the commit, when everything has been looked at.
    const hold = async (table, event, when, act, last) => {
      await db.query(
        last
          ? `CREATE CONSTRAINT TRIGGER stop_halfway AFTER ${event} ON ${table} DEFERRABLE
             INITIALLY DEFERRED FOR EACH ROW ${when} EXECUTE FUNCTION stop_halfway()`
          : `CREATE TRIGGER stop_halfway BEFORE ${event} ON ${table} FOR EACH ROW
             ${when} EXECUTE FUNCTION stop_halfway()`
      )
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
    const start = async (before) => {
      if (batch) await undo(batch)
      await before?.()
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
          await confirmUndo(api, batch.id)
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
          await confirmUndo(api, batch.id)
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

    // Saved titles and requests belong to people, not to the library. They stay either way.
    // When the undo was first, they are for a title outside the library.
    const wishes = async (kind, path, title, id) => {
      const target = `${kind}/${id}`
      const table = kind === 'movie' ? 'movies' : 'tv_shows'
      const season = kind === 'tv' ? { season: 1 } : {}
      const put = () => save(target, title)
      const card = { mediaType: kind, externalId: id, title, year: 2016, genres: [] }
      const pick = (token) => () =>
        ask('for-you/request', { mediaType: kind, externalId: id, mode: 'for-you' }, 'POST', token)
      const cases = {
        save: { event: 'INSERT', write: () => ask('watchlist/' + target, details(title)) },
        request: {
          before: put,
          event: 'UPDATE',
          write: () => ask('me/requests/' + target, season),
        },
        cancel: {
          before: async () => {
            await put()
            await member('me/requests/' + target, season, 'PUT', 204)
          },
          event: 'UPDATE',
          write: () => ask('me/requests/' + target, undefined, 'DELETE'),
        },
        suggestion: { event: 'INSERT', write: pick(viewer.token), status: 200 },
      }
      await db.query(
        `INSERT INTO for_you_pools(user_id,mode,media_type,cards,built_at)
         SELECT id,'for-you',$1,$2,now() FROM users ON CONFLICT DO NOTHING`,
        [kind, JSON.stringify([card])]
      )
      const lists = async () => {
        const of = async (list, by = member) =>
          (await by(list)).items.filter((row) => row.externalId === id)
        return {
          saved: await of('me/watchlist'),
          requests: await of('me/requests'),
          review: await of('requests/pending', api),
        }
      }
      const drop = () => db.query('DELETE FROM recommendation_feedback WHERE external_id=$1', [id])
      const present = async () => !!(await one(`SELECT id FROM ${table} WHERE tmdb_id=$1`, [id]))
      for (const [name, { before, event, write, status = 204 }] of Object.entries(cases)) {
        const label = `${kind} ${name}`
        const asked = name === 'request' || name === 'suggestion'
        const kept = async (inLibrary) => {
          const { saved, requests, review } = await lists()
          const [mine, none] = asked ? [requests, saved] : [saved, requests]
          assert.equal(mine.length, 1, label + ' was confirmed and must be kept')
          assert.equal(none.length, 0, label)
          assert.equal(!!mine[0].id, inLibrary, label + ' must show where the title is')
          if (asked && kind === 'tv') assert.equal(mine[0].season, 1)
          if (!inLibrary) assert.equal(mine[0].status, asked ? 'pending' : 'saved', label)
          // Only a request reaches the administrator, without a name.
          if (!asked) assert.equal(review.length, 0, label + ' is private')
          if (asked && !inLibrary) assert.equal(review.length, 1, label + ' needs an approval')
          for (const secret of [person.id, viewer.email, person.fullName].filter(Boolean))
            assert.ok(!JSON.stringify(review).includes(secret), 'A request is anonymous')
        }
        // The member was first and the undo comes in between.
        await start(before)
        const file = await fileOf(path)
        let answer = await hold('recommendation_feedback', event, '', async () => {
          const pending = write()
          await reached('the member')
          await confirmUndo(api, batch.id)
          await sleep(500)
          return { pending }
        })
        answer = await answer.pending
        await db.query('DROP TRIGGER stop_halfway ON recommendation_feedback')
        await sleep(100)
        batch = await settle(batch.id, 'added')
        assert.equal(answer.status, status, label + ' before the undo: ' + answer.text)
        assert.equal((await fileOf(path))?.id, file.id, label + ' was first, so the title stays')
        await kept(true)
        assert.equal((await stays(batch))[title], asked ? 'requested' : 'used', label)
        await drop()

        // The undo was first. The member comes when nothing but its commit is left.
        await start(before)
        let early = false
        answer = await hold(
          kind === 'movie' ? 'movie_files' : 'episode_files',
          'DELETE',
          `WHEN (OLD.relative_path='${path}')`,
          async () => {
            await confirmUndo(api, batch.id)
            await reached('the undo')
            const pending = write().then((answer) => ((early = true), answer))
            await sleep(300)
            const answered = early
            return { pending, answered }
          },
          true
        )
        assert.equal(answer.answered, false, label + ' was confirmed while the title was going')
        answer = await answer.pending
        await db.query(
          `DROP TRIGGER stop_halfway ON ${kind === 'movie' ? 'movie_files' : 'episode_files'}`
        )
        await sleep(100)
        batch = await settle(batch.id, 'added')
        assert.equal(answer.status, status, label + ' after the undo: ' + answer.text)
        assert.equal(await present(), false, label + ' came too late to keep the title')
        await kept(false)
        assert.ok(!(await wantedNow()).some((row) => row.startsWith(title)), label)
        if (name !== 'request') {
          await drop()
          continue
        }
        // Nothing is wanted until an administrator approves. Twice at once adds it once.
        const approval = { ...season, mediaType: kind, externalId: id, id: null, title, year: null }
        assert.equal((await ask('requests/approve', approval, 'POST')).status, 403)
        // Its file is still in the folder. checkLeftovers looks at that warning.
        const informed = { ...approval, leftover: 'present' }
        const approve = () => ask('requests/approve', informed, 'POST', admin)
        const both = await Promise.all([approve(), approve()])
        assert.deepEqual(both.map((a) => a.status).sort(), [200, 409], JSON.stringify(both))
        const added = await db.query(`SELECT requested FROM ${table} WHERE tmdb_id=$1`, [id])
        assert.deepEqual(added.rows, [{ requested: true }], label + ' must be added once')
        const wanted = await db.query(
          `SELECT DISTINCT season_number AS n FROM episodes e JOIN tv_shows s ON s.id=e.tv_show_id
           WHERE s.tmdb_id=$1 AND e.requested`,
          [id]
        )
        if (kind === 'tv') assert.deepEqual(wanted.rows, [{ n: 1 }], 'Only the season asked for')
        await db.query(`DELETE FROM ${table} WHERE tmdb_id=$1`, [id])
        await drop()
      }

      // An administrator asks for a suggestion. This writes to the title itself.
      for (const undoFirst of [false, true]) {
        const label = `${kind} suggestion of an administrator`
        await start()
        const files_ = kind === 'movie' ? 'movie_files' : 'episode_files'
        const [table_, event, when] = undoFirst
          ? [files_, 'DELETE', `WHEN (OLD.relative_path='${path}')`]
          : ['recommendation_feedback', 'INSERT', '']
        let answer = await hold(
          table_,
          event,
          when,
          async () => {
            let pending
            if (!undoFirst) pending = pick(admin)()
            else await confirmUndo(api, batch.id)
            await reached(undoFirst ? 'the undo' : 'the administrator')
            if (undoFirst) pending = pick(admin)()
            else await confirmUndo(api, batch.id)
            await sleep(500)
            return { pending }
          },
          undoFirst
        )
        answer = await answer.pending
        await db.query(`DROP TRIGGER stop_halfway ON ${table_}`)
        await sleep(100)
        batch = await settle(batch.id, 'added')
        assert.equal(await present(), !undoFirst, label)
        assert.equal(answer.status, undoFirst ? 409 : 200, label + ': ' + answer.text)
        if (undoFirst) {
          assert.match(answer.text, /The library changed/, label)
          const { n } = await one(
            'SELECT count(*)::int AS n FROM recommendation_feedback WHERE external_id=$1',
            [id]
          )
          assert.equal(n, 0, label + ' was refused and must leave nothing')
        } else {
          assert.equal((await stays(batch))[title], 'requested', label)
          await db.query(`UPDATE ${table} SET requested=false WHERE tmdb_id=$1`, [id])
        }
        await drop()
      }
      await db.query('DELETE FROM for_you_pools WHERE cards->0->>$1=$2', ['externalId', id])
    }
    await wishes('movie', files.calm, 'Marble Static', '910010')
    await wishes('tv', files.calmShow, 'Quiet Ferry', '920005')

    // An administrator approves a request from before the addition, while its show goes.
    const approveShow = async (undoFirst) => {
      const id = '920005'
      await start(async () => {
        await save('tv/' + id, 'Quiet Ferry')
        await member('me/requests/tv/' + id, { season: 2 }, 'PUT', 204)
      })
      const review = async () =>
        (await api('requests/pending')).items.filter((row) => row.externalId === id)
      const [row] = await review()
      const { title, season } = row
      const approve = () =>
        ask(
          'requests/approve',
          { mediaType: 'tv', externalId: id, id: row.id, season, title, year: null },
          'POST',
          admin
        )
      const table = undoFirst ? 'episode_files' : 'tv_shows'
      let answer = await hold(
        table,
        undoFirst ? 'DELETE' : 'UPDATE',
        undoFirst ? `WHEN (OLD.relative_path='${files.calmShow}')` : '',
        async () => {
          let pending
          if (!undoFirst) pending = approve()
          else await confirmUndo(api, batch.id)
          await reached('the first of the two')
          if (undoFirst) pending = approve()
          else await confirmUndo(api, batch.id)
          await sleep(500)
          return { pending }
        },
        undoFirst
      )
      answer = await answer.pending
      await db.query(`DROP TRIGGER stop_halfway ON ${table}`)
      await sleep(100)
      batch = await settle(batch.id, 'added')
      assert.equal(answer.status, undoFirst ? 409 : 200, answer.text)
      assert.equal(!!(await fileOf(files.calmShow)), !undoFirst)
      if (undoFirst) {
        // Still open, for the next look.
        const [open] = await review()
        assert.deepEqual([open.id, open.season, open.status], [null, 2, 'pending'])
      } else {
        assert.equal((await stays(batch))['Quiet Ferry'], 'requested')
        await db.query(
          `UPDATE episodes SET requested=false WHERE tv_show_id=(SELECT id FROM tv_shows WHERE tmdb_id='920005')`
        )
        await db.query(
          `UPDATE seasons SET requested=false WHERE tv_show_id=(SELECT id FROM tv_shows WHERE tmdb_id='920005')`
        )
        await db.query("UPDATE tv_shows SET requested=false WHERE tmdb_id='920005'")
      }
      await db.query('DELETE FROM recommendation_feedback WHERE external_id=$1', [id])
    }
    await approveShow(false)
    await approveShow(true)
    assert.deepEqual(heard, [], 'Neither order may search or download')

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

  // A request for a title whose file an undo left behind. Approving it would download the
  // title again, so the administrator is told what is on the disk right now, and decides.
  // Discover and the pages of titles ask the same question before they make a title wanted.
  async function checkLeftovers() {
    const targets = [
      ['movie', files.calm, 'Marble Static', '910010', {}],
      ['tv', files.calmShow, 'Quiet Ferry', '920005', { season: 1 }],
    ]
    const send = async (body, token) => {
      const response = await fetch(`http://${env.BIND_ADDR}/api/v1/requests/approve`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + token },
        body: JSON.stringify(body),
      })
      return { status: response.status, body: await response.json() }
    }
    for (const [kind, path, title, id, season] of targets) {
      const table = kind === 'movie' ? 'movies' : 'tv_shows'
      const count = async () =>
        (await one(`SELECT count(*)::int AS n FROM ${table} WHERE tmdb_id=$1`, [id])).n
      const pending = async () =>
        (await api('requests/pending')).items.filter((row) => row.externalId === id)
      const approve = async (leftover, token = admin) => {
        const [row] = await pending()
        const body = { mediaType: kind, externalId: id, id: row.id, title, year: null, ...season }
        return send({ ...body, leftover }, token)
      }
      const refused = async (state, leftover) => {
        const answer = await approve(leftover)
        assert.equal(answer.status, 409, `${title} ${state}: ` + JSON.stringify(answer.body))
        assert.deepEqual(answer.body.leftover, {
          state,
          count: 1,
          paths: [path],
          folders: [{ id: root, name: 'Shared shelf' }],
        })
        assert.equal(await count(), 0, 'A warning must not add the title')
        assert.equal((await pending()).length, 1, 'The request stays open')
      }
      // Once approved, the title is wanted. Take it away again for the next case.
      const approved = async (leftover) => {
        const answer = await approve(leftover)
        assert.equal(answer.status, 200, title + ': ' + JSON.stringify(answer.body))
        assert.equal(await count(), 1)
        assert.equal(await fileOf(path), undefined, 'An approval never links a file')
        await db.query(`DELETE FROM ${table} WHERE tmdb_id=$1`, [id])
      }

      let batch = await settle((await begin()).id, 'added')
      batch = await undo(batch)
      await save(`${kind}/${id}`, title)
      await member(`me/requests/${kind}/${id}`, season, 'PUT', 204)

      await refused('present')
      // Less than what is known now was accepted.
      await refused('present', 'unknown')
      await refused('present', 'changed')
      // Members get neither the approval nor the paths.
      const answer = await send(
        { mediaType: kind, externalId: id, id: null, title, year: null, ...season },
        viewer.token
      )
      assert.deepEqual([answer.status, answer.body.leftover], [403, undefined])
      const name = path.split('/').pop()
      // Before a title is wanted in Discover or on its page. Asking changes nothing.
      const where = 'imports/leftover?'
      const look = async (query, by = api) => {
        const { leftover } = await by(where + new URLSearchParams({ kind, id, ...query }))
        return leftover && [leftover.state, ...leftover.paths]
      }
      assert.deepEqual(await look({}), ['present', path])
      assert.deepEqual(await look({ id: '910099' }), null, 'An ordinary title has no question')
      if (kind === 'movie') {
        // Typed in, so without an ID.
        const typed = { id: '', title: title.toUpperCase() }
        assert.deepEqual(await look({ ...typed, year: 2016 }), ['present', path])
        assert.deepEqual(await look({ ...typed, year: 2015 }), null)
      } else {
        for (const [seasons, episode, found] of [
          ['1', '1', true],
          ['2,1', '', true],
          ['1', '2', false],
          ['2', '', false],
          ['0', '', false],
        ]) {
          const answer = await look({ seasons, ...(episode && { episode }) })
          assert.deepEqual(answer, found ? ['present', path] : null, seasons + ' ' + episode)
        }
        await api(where + 'kind=tv&id=1&seasons=x', undefined, 'GET', 422)
      }
      await api(where + 'kind=book&id=1', undefined, 'GET', 422)
      const denied = await fetch(`http://${env.BIND_ADDR}/api/v1/${where}kind=${kind}&id=${id}`, {
        headers: { Authorization: 'Bearer ' + viewer.token },
      })
      assert.equal(denied.status, 403)
      assert.ok(!(await denied.text()).includes(name), 'Members get no path')
      assert.equal(await count(), 0)
      for (const list of ['me/requests', 'me/watchlist'])
        assert.ok(!JSON.stringify(await member(list)).includes(name))

      // The storage is away: nobody can say whether the file is.
      await rename(folder, folder + ' away')
      await refused('unknown')
      assert.deepEqual(await look({}), ['unknown', path])
      await mkdir(folder)
      await refused('unknown')
      await rm(folder, { recursive: true })
      await rename(folder + ' away', folder)
      await refused('present')

      // The storage is there and the file is not, so there is nothing to warn about.
      const place_ = join(folder, dirname(path))
      await rename(place_, folder + ' title')
      assert.deepEqual(await look({}), null)
      await approved()
      await rename(folder + ' title', place_)

      // Checking the folder only shows the file. It is linked when someone confirms that.
      const review = await settle((await api(at, { rootId: root })).id, 'review')
      assert.equal(await count(), 0)
      await refused('present')
      await api(`${at}/${review.id}/add`, { revision: review.revision })
      batch = await settle(review.id, 'added')
      const linkedNow = await fileOf(path)
      assert.ok(linkedNow, 'The confirmed file is linked')
      assert.deepEqual(await look({}), null, 'What is linked is not asked about')
      if (kind === 'movie') {
        assert.deepEqual(await pending(), [], 'Nothing is left to approve')
      } else {
        // The rest of the season is still missing. Approving asks for that only.
        const answer = await approve()
        assert.equal(answer.status, 200, JSON.stringify(answer.body))
        const { rows } = await db.query(
          `SELECT episode_number AS n,has_file FROM episodes e JOIN tv_shows s ON s.id=e.tv_show_id
           WHERE s.tmdb_id=$1 AND e.requested ORDER BY 1`,
          [id]
        )
        assert.deepEqual(
          rows,
          [2, 3, 4].map((n) => ({ n, has_file: false }))
        )
        for (const table of ['episodes', 'seasons'])
          await db.query(
            `UPDATE ${table} SET requested=false WHERE tv_show_id=(SELECT id FROM tv_shows WHERE tmdb_id=$1)`,
            [id]
          )
        await db.query('UPDATE tv_shows SET requested=false WHERE tmdb_id=$1', [id])
      }
      assert.equal(await count(), 1)
      assert.equal((await linked()).filter((row) => row === path).length, 1)
      const wanted = await wantedNow()
      assert.ok(!wanted.some((row) => row.startsWith(title)), 'Linked, so not wanted: ' + wanted)

      // Another file in its place is not proof of the title, and approving stays possible.
      await db.query('DELETE FROM recommendation_feedback WHERE external_id=$1', [id])
      batch = await undo(batch)
      assert.equal(await count(), 0)
      await save(`${kind}/${id}`, title)
      await member(`me/requests/${kind}/${id}`, season, 'PUT', 204)
      await place(path, 'something else')
      assert.deepEqual(await look({}), ['changed', path])
      await refused('changed')
      await refused('changed', 'unknown')
      await approved('changed')
      await db.query('DELETE FROM recommendation_feedback WHERE external_id=$1', [id])
    }
    // In the library before the addition, so the undo only took its file.
    const winter = await one("SELECT id,has_file FROM movies WHERE tmdb_id='910007'")
    assert.equal(winter.has_file, false)
    for (const id of ['910007', winter.id]) {
      const { leftover } = await api('imports/leftover?kind=movie&id=' + id)
      assert.equal(leftover.state, 'present')
      assert.ok(leftover.paths.includes(files.wanted))
      // Another test left the same film in a folder of its own.
      assert.ok(leftover.folders.some((folder) => folder.id === root))
    }
    assert.deepEqual(heard, [], 'Warnings and checks must not search or download')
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
        await confirmUndo(api, partial.id)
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
    // A report does not take turns with the undo. It is seen by a last look before the commit.
    const report = { section: 'movies', id: calm.item, reason: 'audio' }
    await held(() => member('reports', report, 'POST', 200))
    await kept('reported')
    await db.query('DELETE FROM problem_reports WHERE item_id=$1', [calm.item])
    // checkTurns saves this one again and again.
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
    await checkLeftovers()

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
    await confirmUndo(api, partial.id)
    // Longer than PostgreSQL waits before it ends a deadlock.
    await sleep(1500)
    await db.query(watch, [person.id, first])
    await db.query('COMMIT')
    partial = await settle(partial.id, 'added')
    assert.deepEqual(await stays(partial), { 'Quiet Ferry': 'used' })
    await db.query('DELETE FROM user_watched WHERE item_id=ANY($1)', [[first, final]])
    partial = await undo(partial)
    assert.equal(await idOf('tv_shows', 'Quiet Ferry'), undefined)

    // Half an addition, used and then undone. An undo without a saved confirmation ends.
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
    assert.deepEqual(await linked(), before)
    last = await undo(last, 2)
    assert.deepEqual(await stays(last), { 'Quiet Ferry': 'used' })
    assert.deepEqual(
      await linked(),
      before.filter((path) => path !== files.calm)
    )

    // A paused addition. Looking at its undo as often as you like changes nothing, two
    // confirmations count once, and the file that was still waiting is never added.
    const spare = movie('Nobody Knows', 1999)
    await place(spare)
    const pause = async (check, added) => {
      const waiting = check.files.filter((file) => !added.includes(file.path)).map((f) => f.id)
      // As a restart in the middle of an addition leaves it.
      await db.query("UPDATE folder_check_files SET state='queued' WHERE id=ANY($1)", [waiting])
      await db.query(
        "UPDATE folder_checks SET phase='adding',added_at=coalesce(added_at,now()) WHERE id=$1",
        [check.id]
      )
      const now = await api(`${at}/${check.id}`)
      assert.deepEqual([now.phase, now.interrupted], ['adding', true])
      assert.deepEqual([now.progress.added, now.progress.queued], [added.length, waiting.length])
    }
    await automatic(true)
    heard.length = 0
    let half = await settle((await api(at, { rootId: root })).id, 'review')
    assert.deepEqual(
      half.files.filter((file) => file.selected).map((file) => file.path).sort(),
      [files.calm, files.wanted].sort()
    )
    await api(`${at}/${half.id}/add`, { revision: half.revision })
    half = await settle(half.id, 'added')
    await play(files.calm, 400)
    await pause(half, [files.calm, files.wanted])
    const paused = [await linked(), await wantedNow()]
    for (let i = 0; i < 3; i++) {
      const { stays: kept, revision, ...rest } = await api(`${at}/${half.id}/undo`)
      assert.match(revision, /^[0-9a-f]{16}$/)
      const state = { waiting: half.files.length - 2, paused: true, running: false }
      assert.deepEqual(rest, { remove: 0, restore: 1, files: 1, wanted: 1, ...state })
      assert.deepEqual(kept.map((title) => [title.title, title.reasons]), [['Marble Static', ['used']]])
    }
    assert.deepEqual([await linked(), await wantedNow()], paused)
    assert.equal((await api(`${at}/${half.id}`)).phase, 'adding')
    half = await undo(half, 2)
    assert.deepEqual(await linked(), paused[0].filter((path) => path !== files.wanted))
    assert.deepEqual(await wantedNow(), [...paused[1], 'Winter Cipher'].sort())
    assert.equal(half.files.filter((file) => file.state === 'undone').length, 1)

    // Nothing was added yet, so there is nothing to look at and the addition just ends.
    let empty = await settle((await api(at, { rootId: root })).id, 'review')
    await pause(empty, [])
    const untouched = [await linked(), await wantedNow()]
    empty = await undo(empty)
    assert.deepEqual([await linked(), await wantedNow()], untouched)
    assert.ok(!empty.files.some((file) => ['added', 'queued'].includes(file.state)))
    assert.deepEqual(heard, [], 'Neither undo may search or download')
    await automatic(false)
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
