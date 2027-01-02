// Linking a library file whose title is not in the catalog yet. Called by fresh.mjs with
// automatic downloads and upgrades on. "Search missing" shares the scheduler's candidates,
// checks and dispatch, so this does not wait for its 60-second tick.
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

const group = (n) => `7d0f3a52-9c1e-4c55-8b0a-6f1d2e3c4b0${n}`
// The first of each pair has its file on disk. The second goes through the normal Add.
const pairs = [
  {
    kind: 'movie',
    section: 'movies',
    file: 'Brass Weather (2009)/Brass.Weather.2009.720p.WEB.mkv',
    owned: { title: 'Brass Weather', year: 2009, providerId: '900101' },
    wanted: { title: 'Copperline', year: 2021, providerId: '900102' },
    releases: ['Brass.Weather.2009.1080p.BluRay', 'Copperline.2021.1080p.BluRay'],
  },
  {
    kind: 'book',
    section: 'books',
    file: 'Mira Vale - The Salt Atlas.epub',
    owned: { title: 'The Salt Atlas', year: 2019, providerId: '/works/OL91W', creator: 'Mira Vale', creatorId: '/authors/OL91A' },
    wanted: { title: 'Glass Harvest', year: 2018, providerId: '/works/OL92W', creator: 'Ola Fenn', creatorId: '/authors/OL92A' },
    releases: ['Mira.Vale.The.Salt.Atlas.epub', 'Ola.Fenn.Glass.Harvest.epub'],
  },
  {
    kind: 'track',
    section: 'albums',
    file: 'The Low Tides/Night Ferry (2001)/02 Lanterns.flac',
    owned: { title: 'Night Ferry', year: 2001, providerId: group(1), creator: 'The Low Tides', creatorId: group(3) },
    wanted: { title: 'Slow Static', year: 2003, providerId: group(2), creator: 'Pale Motors', creatorId: group(4) },
    releases: ['The.Low.Tides.Night.Ferry.MP3.320', 'Pale.Motors.Slow.Static.MP3.320'],
  },
]
export const albumTracks = {
  releases: [
    {
      status: 'Official',
      media: [
        {
          'position': 1,
          'track-count': 2,
          'tracks': [
            { position: 1, title: 'Harbor' },
            { position: 2, title: 'Lanterns' },
          ],
        },
      ],
    },
  ],
}

export async function checkNewTitles(api, db, env, viewer) {
  const sent = []
  const releases = pairs.flatMap((pair) => pair.releases)
  const mock = createServer((req, res) => {
    if (req.method === 'POST') {
      let body = ''
      req.on('data', (part) => (body += part))
      req.on('end', () => {
        sent.push(releases.find((name) => (req.url + body).includes(name)) ?? 'unknown')
        res.end(JSON.stringify({ status: true, nzo_ids: ['new-title-' + sent.length] }))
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
    ['indexers', { name: 'New title source', url: 'http://127.0.0.1:' + port }],
    ['downloadclients', { name: 'New title client', type: 'sabnzbd', host: '127.0.0.1', port }],
  ]) {
    const full = { ...body, apiKey: 'fixture', priority: 0, enabled: true }
    connections.push([path + '/' + (await api(path, full)).id, full])
  }
  const roots = {}
  for (const { kind, section, file } of pairs) {
    const path = join(env.HAMSTER_MEDIA_ROOT, 'owned-' + section)
    await mkdir(dirname(join(path, file)), { recursive: true })
    await writeFile(join(path, file), 'fictional ' + kind)
    const media = section === 'albums' ? 'music' : section
    const { rows } = await db.query(
      'INSERT INTO root_folders(name,path,media_type,created_at) VALUES($1,$2,$3,now()) RETURNING id',
      ['Owned ' + section, path, media]
    )
    roots[kind] = { id: rows[0].id, path }
    // The Review page lists the file, and one of the same name in another folder.
    for (const name of [file, 'Other/' + file])
      await db.query(
        `INSERT INTO unmatched_files(root_folder_id,relative_path,file_name,media_type,created_at)
         VALUES($1,$2,'file',$3,now())`,
        [rows[0].id, name, media]
      )
  }
  let { revision } = await api('automation')
  const mode = async (name) => {
    const rules = Object.fromEntries(
      ['movies', 'tvshows', 'albums', 'books'].map((key) => [
        key,
        { mode: name, upgrades: name === 'automatic' && key === 'movies' },
      ])
    )
    const body = { revision, rules, confirmAutomatic: name === 'automatic' }
    ;({ revision } = await api('automation', body, 'PUT'))
  }
  // Every row a title, its creator, tracks, file, request or download could leave behind.
  const snapshot = async () => {
    const tables = ['movies', 'books', 'authors', 'albums', 'artists', 'tracks', 'movie_files']
    tables.push('book_files', 'track_files', 'downloads', 'watchlist', 'unmatched_files')
    const found = {}
    for (const table of tables) {
      const exists = await db.query('SELECT to_regclass($1) AS t', [table])
      if (exists.rows[0].t)
        found[table] = (
          await db.query(`SELECT coalesce(json_agg(t ORDER BY t.id::text),'[]') AS rows FROM ${table} t`)
        ).rows[0].rows
    }
    return found
  }
  const preview = (pair, change = {}, expected = 200) =>
    api(
      'imports/new-title/preview',
      { kind: pair.kind, source: pair.file, rootId: roots[pair.kind].id, ...pair.owned, ...change },
      'POST',
      expected
    )
  const confirm = (body, expected = 200) =>
    api('imports/new-title/confirm', body, 'POST', expected)
  const [movie, book, track] = pairs
  try {
    await mode('automatic')
    const before = await snapshot()

    // Looking and cancelling save nothing, for every kind.
    for (const pair of pairs) assert.ok((await preview(pair)).token)
    assert.deepEqual(await snapshot(), before, 'A preview must not save anything')

    // Neither does a refused preview.
    await preview(movie, { kind: 'episode' }, 400)
    await preview(movie, { source: '../' + movie.file }, 422)
    await preview(movie, { source: 'missing.mkv' }, 422)
    await preview(movie, { rootId: roots.book.id }, 404)
    await api('imports/new-title/preview', {}, 'POST', 403, viewer.token)

    // A failed link takes the title with it. The file changed after the preview:
    for (const pair of pairs) {
      const { token, tracks } = await preview(pair)
      const path = join(roots[pair.kind].path, pair.file)
      const content = await readFile(path)
      await writeFile(path, content + ' changed')
      await confirm({ token, ...tracks[1] }, 409)
      await writeFile(path, content)
      assert.deepEqual(await snapshot(), before, pair.kind + ' must be rolled back')
      await confirm({ token, ...tracks[1] }, 409)
    }
    const album = await preview(track)
    assert.deepEqual(album.tracks.map((t) => t.title), ['Harbor', 'Lanterns'])
    await confirm({ token: album.token }, 400)
    assert.deepEqual(await snapshot(), before)

    // Someone adds the same title the normal way while the preview is open: that request stays.
    const race = { title: 'Quiet Meridian', year: 2015, providerId: '900103' }
    const open = await preview(movie, race)
    const added = await api('discovery', { kind: 'movies', rootFolderId: roots.movie.id, ...race }, 'POST', 201)
    await confirm({ token: open.token }, 409)
    await preview(movie, race, 409)
    const flags = async (table, id, columns) =>
      Object.values((await db.query(`SELECT ${columns} FROM ${table} WHERE id=$1`, [id])).rows[0])
    assert.deepEqual(await flags('movies', added.id, 'requested,monitored,has_file'), [true, true, false])

    // A followed author keeps being followed when a book of theirs is linked.
    await db.query(
      `INSERT INTO authors(name,sort_name,openlibrary_id,root_folder_id,monitored,created_at)
       VALUES('Mira Vale','mira vale','/authors/OL91A',$1,true,now())`,
      [roots.book.id]
    )
    const queued = (await snapshot()).downloads

    const ids = []
    for (const pair of pairs) {
      const { token, tracks, destination } = await preview(pair)
      assert.equal(destination, join(roots[pair.kind].path, pair.file))
      const { id } = await confirm({ token, ...tracks[1] })
      ids.push(id)
      pair.id = id
      await confirm({ token, ...tracks[1] }, 409)
      assert.equal(await readFile(join(roots[pair.kind].path, pair.file), 'utf8'), 'fictional ' + pair.kind)
      await preview(pair, { title: 'Another title', providerId: undefined }, 409)
    }
    assert.deepEqual(await flags('movies', movie.id, 'requested,monitored,has_file'), [false, false, true])
    assert.deepEqual(await flags('books', book.id, 'requested,has_file'), [false, true])
    assert.deepEqual(await flags('albums', track.id, 'requested'), [false])
    const review = await db.query(
      'SELECT relative_path,status FROM unmatched_files WHERE root_folder_id=ANY($1)',
      [Object.values(roots).map((root) => root.id)]
    )
    assert.equal(review.rows.length, 6)
    for (const row of review.rows)
      assert.equal(row.status, row.relative_path.startsWith('Other/') ? 'pending' : 'matched')
    const { rows } = await db.query(
      'SELECT title,requested,has_file FROM tracks WHERE album_id=$1 ORDER BY track_number',
      [track.id]
    )
    assert.deepEqual(rows, [
      { title: 'Harbor', requested: false, has_file: false },
      { title: 'Lanterns', requested: false, has_file: true },
    ])
    const creators = await db.query(
      `SELECT name,monitored FROM authors WHERE name='Mira Vale'
       UNION ALL SELECT name,monitored FROM artists WHERE name='The Low Tides' ORDER BY name`
    )
    assert.deepEqual(creators.rows, [
      { name: 'Mira Vale', monitored: true },
      { name: 'The Low Tides', monitored: false },
    ])

    // The normal Add still asks for a download, which also proves that sending works here.
    for (const { kind, section, wanted } of pairs) {
      const body = { kind: section, rootFolderId: roots[kind].id, ...wanted }
      ids.push((await api('discovery', body, 'POST', 201)).id)
    }
    await api('missing/search-all', { itemIds: ids })
    for (let i = 0; (await api('missing/search-all')).running; i++) {
      assert.ok(i < 300, 'The search did not finish')
      await sleep(100)
    }
    assert.deepEqual(sent.toSorted(), pairs.map((pair) => pair.releases[1]).toSorted())
    // Nothing to search or upgrade for the linked titles alone, and older downloads are unchanged.
    await api('missing/search-all', { itemIds: pairs.map((pair) => pair.id) }, 'POST', 409)
    const known = new Set(queued.map((row) => row.id))
    assert.deepEqual((await snapshot()).downloads.filter((row) => known.has(row.id)), queued)
    await mode('manual')
    for (const [path, body] of connections) await api(path, { ...body, enabled: false }, 'PUT')
  } finally {
    mock.close()
  }
  console.log('Passed linking files to new movies, books and albums without a download or upgrade')
}
