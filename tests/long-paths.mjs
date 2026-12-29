// Called only by fresh.mjs. Links and plays invented files whose paths inside the library
// folder are longer than the 255 characters older databases could store.
import assert from 'node:assert/strict'
import { appendFile, copyFile, mkdir, rm } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

const chars = (text) => [...text].length
// Extend the last folder so the whole path has exactly this many characters.
const sized = (folder, name, length) => {
  const path = folder + '~'.repeat(length - chars(folder) - chars(name) - 1) + '/' + name
  assert.equal(chars(path), length)
  return path
}
const part = (text, n) => (text + ' ').repeat(n).trim()
const latin = [1, 2, 3].map((n) => part('Invented Shelf ' + n, 4)).join('/') + '/'
const kana = [1, 2, 3, 4].map((n) => '架空の映画棚'.repeat(11) + n).join('/')
const accents = [1, 2, 3, 4].map((n) => part('Größe Übermaß ' + n, 5)).join('/')

const edge = sized(latin + 'Edge', 'Amber Field.mp4', 255)
export const movies = [
  { title: 'Amber Field', path: edge },
  { title: 'Birch Hollow', path: sized(latin + 'Edge', 'Birch Hollow.mp4', 256) },
  // The registered path above, plus four characters.
  { title: 'Amber Field Again', path: edge + '.mp4' },
  { title: 'Cedar Lantern', path: kana + '/雪の灯台.mp4' },
  // Same first 300 characters. Only the end differs.
  { title: 'Delta One', path: sized(latin + 'Twins', 'Delta 1.mp4', 320) },
  { title: 'Delta Two', path: sized(latin + 'Twins', 'Delta 2.mp4', 320) },
  // The same name composed and decomposed: two files, two exact names.
  { title: 'Echo Composed', path: accents + '/Écho.mp4'.normalize('NFC') },
  { title: 'Echo Decomposed', path: accents + '/Écho.mp4'.normalize('NFD') },
]

export async function checkLongPaths(api, base, db, env, viewer, admin, clip) {
  const folder = join(env.HAMSTER_MEDIA_ROOT, 'Deep shelf')
  const show = join(env.HAMSTER_MEDIA_ROOT, 'Deep shows')
  const books = join(env.HAMSTER_MEDIA_ROOT, 'Deep books')
  const roots = {}
  const session = (await api('login', admin)).token
  const get = (path, headers, token = viewer.token) =>
    fetch(base + '/api/v1/' + path, { headers: { Authorization: 'Bearer ' + token, ...headers } })
  const insert = async (sql, values) => (await db.query(sql + ' RETURNING id', values)).rows[0].id
  try {
    for (const [mediaType, path] of [
      ['movies', folder],
      ['tv', show],
      ['books', books],
    ]) {
      await mkdir(path)
      roots[mediaType] = (await api('rootfolders', { mediaType, path, name: 'Deep ' + mediaType })).id
    }
    const items = []
    for (const [i, movie] of movies.entries()) {
      const file = join(folder, movie.path)
      await mkdir(dirname(file), { recursive: true })
      await copyFile(clip, file)
      // A trailing MP4 "free" box: still playable, but every file has its own bytes.
      const box = Buffer.alloc(9, i + 65)
      box.writeUInt32BE(9, 0)
      box.write('free', 4)
      await appendFile(file, box)
      const id = await insert(
        'INSERT INTO movies(title,root_folder_id,created_at) VALUES($1,$2,now())',
        [movie.title, roots.movies]
      )
      items.push({ ...movie, id, kind: 'movie', root: roots.movies, tail: i + 65 })
    }
    const long = (name) => sized(latin + 'Edge', name, 400)
    const showId = await insert(
      "INSERT INTO tv_shows(title,root_folder_id,created_at) VALUES('Deep Show',$1,now())",
      [roots.tv]
    )
    const seasonId = await insert(
      'INSERT INTO seasons(tv_show_id,season_number,created_at) VALUES($1,1,now())',
      [showId]
    )
    const episode = await insert(
      "INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,title,created_at) VALUES($1,$2,1,1,'Pilot',now())",
      [showId, seasonId]
    )
    const authorId = await insert(
      "INSERT INTO authors(name,root_folder_id,created_at) VALUES('Deep Author',$1,now())",
      [roots.books]
    )
    const book = await insert(
      "INSERT INTO books(author_id,title,created_at) VALUES($1,'Deep Book',now())",
      [authorId]
    )
    const others = [
      { title: 'Pilot', path: long('Deep Show S01E01.mp4'), id: episode, kind: 'episode', root: roots.tv, dir: show },
      { title: 'Deep Book', path: long('Deep Book.epub'), id: book, kind: 'book', root: roots.books, dir: books },
    ]
    for (const other of others) {
      await mkdir(dirname(join(other.dir, other.path)), { recursive: true })
      await copyFile(clip, join(other.dir, other.path))
    }

    const scan = async (kind, root) => {
      const files = []
      let after
      do {
        const report = await api(
          `imports/candidates?rootId=${root}&kind=${kind}` +
            (after == null ? '' : '&after=' + encodeURIComponent(after))
        )
        assert.equal(report.skipped, 0)
        files.push(...report.files)
        after = report.next
      } while (after != null)
      return files.map((file) => file.path).sort()
    }
    assert.deepEqual(await scan('movie', roots.movies), movies.map((m) => m.path).sort())

    // With automatic migrations off, the old limit remains. The message must say what to do.
    await db.query('ALTER TABLE movie_files ALTER COLUMN relative_path TYPE varchar(255)')
    const refused = await api('imports/preview', {
      source: items[1].path,
      kind: 'movie',
      targetId: items[1].id,
      rootId: roots.movies,
      linkInPlace: true,
    })
    const reply = await fetch(base + '/api/v1/imports/confirm', {
      method: 'POST',
      headers: { 'Authorization': 'Bearer ' + session, 'Content-Type': 'application/json' },
      body: JSON.stringify({ token: refused.token }),
    })
    assert.equal(reply.status, 409)
    assert.match((await reply.json()).error, /HAMSTER_MIGRATE=true/)
    const { has_file: linked } = (
      await db.query('SELECT has_file FROM movies WHERE id=$1', [items[1].id])
    ).rows[0]
    assert.ok(!linked)
    await db.query('ALTER TABLE movie_files ALTER COLUMN relative_path TYPE text')

    const failed = []
    const link = async (item) => {
      const plan = await api('imports/preview', {
        source: item.path,
        kind: item.kind,
        targetId: item.id,
        rootId: item.root,
        linkInPlace: true,
      })
      assert.ok(plan.destination.endsWith('/' + item.path))
      try {
        item.fileId = (await api('imports/confirm', { token: plan.token })).fileId
      } catch (error) {
        failed.push(`${item.kind} ${item.title}, ${chars(item.path)} characters: ${error.message}`)
      }
    }
    for (const item of [...items, ...others]) await link(item)
    assert.deepEqual(failed, [])

    // Exact names in the database, nothing left to scan, and each title has its own file.
    for (const item of items) {
      const { rows } = await db.query('SELECT id,relative_path FROM movie_files WHERE movie_id=$1', [item.id])
      assert.deepEqual(rows, [{ id: item.fileId, relative_path: item.path }])
      const whole = await get('playback/movie/' + item.fileId)
      assert.equal(whole.status, 200)
      assert.equal(Buffer.from(await whole.arrayBuffer()).at(-1), item.tail, item.title)
      const range = await get('playback/movie/' + item.fileId, { Range: 'bytes=0-63' })
      assert.equal(range.status, 206)
      assert.equal((await range.arrayBuffer()).byteLength, 64)
      const info = await (await get(`playback/movie/${item.fileId}/info`)).json()
      assert.ok(info.duration > 0, item.title)
      const converted = await get(`playback/movie/${item.fileId}?transcode=1`)
      assert.equal(converted.status, 200)
      assert.ok((await converted.arrayBuffer()).byteLength > 500, item.title)
    }
    assert.equal((await get('playback/episode/' + others[0].fileId)).status, 200)
    assert.equal((await get(`files/books/${others[1].fileId}/download`)).status, 200)
    for (const item of [items[0], ...others]) assert.deepEqual(await scan(item.kind, item.root), [])

    // Long paths get the same checks as short ones.
    const spare = await insert(
      "INSERT INTO movies(title,root_folder_id,created_at) VALUES('Spare',$1,now())",
      [roots.movies]
    )
    const preview = (source, expected) =>
      api(
        'imports/preview',
        { source, kind: 'movie', targetId: spare, rootId: roots.movies, linkInPlace: true },
        'POST',
        expected
      )
    const last = movies.at(-2).path
    await preview('../Deep shelf/' + last, 422)
    await preview(dirname(last) + '/../' + last.split('/').at(-2) + '/' + last.split('/').at(-1), 422)
    await preview('/' + last, 422)
    await preview(last.replace('.mp4', '.mkv'), 422)
    const again = await preview(last)
    await api('imports/confirm', { token: again.token }, 'POST', 409)
    assert.equal((await db.query('SELECT FROM movie_files WHERE movie_id=$1', [spare])).rowCount, 0)

    // A converted copy is stored beside its original, so its path is even longer.
    const profile = await api('versionprofiles', {
      name: 'Deep copy', label: 'Small', maxHeight: 480, quality: 'small', audio: 'stereo', subtitles: false,
    })
    const twin = items[4]
    await api(`movies/${twin.id}/versions`, { profileId: profile.id })
    let version
    for (let i = 0; i < 150 && version?.status !== 'ready'; i++) {
      await sleep(200)
      version = (await api(`movies/${twin.id}/versions`)).versions[0]
      assert.notEqual(version.status, 'failed', version.error)
    }
    assert.equal(version.status, 'ready')
    assert.equal(version.path, twin.path.replace('.mp4', ' - Small.mkv'))
    assert.equal((await get(`versions/${version.id}/download`, {}, session)).status, 200)

    // Unlinking keeps the file on disk, so it can be found and linked again.
    const other = items[5]
    await api('files/removal/detach', {
      section: 'movies', id: other.id, files: [{ id: other.fileId, path: other.path }],
    })
    assert.ok((await scan('movie', roots.movies)).includes(other.path))
    await link(other)
    assert.deepEqual(failed, [])

    console.log('Passed linking and playback of paths up to 400 characters, with Unicode and similar prefixes')
  } finally {
    const ids = Object.values(roots)
    await db.query('DELETE FROM movies WHERE root_folder_id=ANY($1)', [ids])
    await db.query("DELETE FROM version_profiles WHERE label='Small'")
    await db.query('DELETE FROM tv_shows WHERE root_folder_id=ANY($1)', [ids])
    await db.query('DELETE FROM authors WHERE root_folder_id=ANY($1)', [ids])
    await db.query('DELETE FROM root_folders WHERE id=ANY($1)', [ids])
    for (const path of [folder, show, books]) await rm(path, { recursive: true, force: true })
  }
}
