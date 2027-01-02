// Called only by fresh.mjs on its newly created database and temporary media roots.
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { once } from 'node:events'
import { mkdir, readFile, rm, stat, utimes, writeFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const releases = [
  '[Group] Blue Harbor - 27 [1080p][A1B2C3D4]',
  '[Group] Blue Harbor - 03 [1080p][A1B2C3D4]',
  'Garden.Weekly.2026-12-24.PDF',
  'Garden.Weekly.2026-12-17.PDF',
  'Night.Post.004.2024.Digital.CBZ',
  'Night.Post.007.2024.Digital.CBZ',
  'Ann Lee - Long Road (Unabridged) M4B',
  'Ann Lee - Long Road EPUB',
]
const escape = (text) => text.replaceAll('&', '&amp;')

export async function checkFormats(api, base, db, env, viewer, password) {
  const mock = createServer((req, res) => {
    const items = releases
      .map(
        (title) =>
          `<item><title>${escape(title)}</title><enclosure length="250000000" url="/file"/></item>`
      )
      .join('')
    res.end('<rss><channel>' + items + '</channel></rss>')
  })
  mock.listen(0, '127.0.0.1')
  await once(mock, 'listening')
  try {
    // The previous fixture's server is gone.
    await db.query('DELETE FROM indexers')
    await db.query(
      "INSERT INTO indexers(name,type,settings,created_at) VALUES('Formats','newznab',$1,now())",
      [{ baseUrl: 'http://127.0.0.1:' + mock.address().port, apiKey: 'fixture' }]
    )
    const folder = async (mediaType, name) => {
      const path = join(env.HAMSTER_MEDIA_ROOT, name)
      await mkdir(path)
      const { rows } = await db.query(
        'INSERT INTO root_folders(name,path,media_type,created_at) VALUES($1,$2,$3,now()) RETURNING id',
        [name, path, mediaType]
      )
      return rows[0].id
    }
    const rootFolderId = await folder('books', 'shelf')
    const accepted = async (path) =>
      (await api(path + '/releases')).filter((r) => r.accepted).map((r) => r.title)

    // Comics: add a range, find more on the indexer, import a pack.
    const comic = {
      kind: 'comic',
      title: 'Night Post',
      issues: '1-4',
      requested: true,
      rootFolderId,
    }
    const member = (path, body, status) => api(path, body, 'POST', status, viewer.token)
    await member('editions/series', comic, 403)
    const series = await api('editions/series', comic, 'POST', 201)
    assert.equal(series.issues, 4)
    const offers = await api(`authors/${series.id}/issues/available`)
    assert.deepEqual(
      offers.issues.map((row) => row.issue),
      ['7']
    )
    assert.equal(
      (await api(`editions/series/${series.id}/issues`, { issues: '7', requested: true })).added,
      1
    )
    let shelf = await api('authors/' + series.id)
    assert.equal(shelf.kind, 'comic')
    assert.deepEqual(
      shelf.books.map((book) => book.issue),
      ['1', '2', '3', '4', '7']
    )
    assert.deepEqual(await accepted('books/' + shelf.books[3].id), [releases[4]])

    const settled = new Date(Date.now() - 120000)
    const download = async (dir, files) => {
      await mkdir(join(env.HAMSTER_DOWNLOAD_ROOT, dir))
      for (const [name, write] of files) {
        const path = join(env.HAMSTER_DOWNLOAD_ROOT, dir, name)
        await write(path)
        await utimes(path, settled, settled)
      }
    }
    const importPack = async (kind, collection, dir) => {
      const preview = await api('imports/pack/preview', {
        kind,
        collection,
        folder: dir,
        method: 'copy',
      })
      const selected = preview.files.flatMap((file, index) => (file.id ? [index] : []))
      await api('imports/pack/confirm', { token: preview.token, selected })
      return selected.length
    }
    const text = (path) => writeFile(path, 'fixture')
    await download('Night Post', [
      ['Night Post 001 (2024).cbz', text],
      ['Night Post 002 (2024).cbz', text],
    ])
    assert.equal(await importPack('book', series.id, 'Night Post'), 2)
    shelf = await api('authors/' + series.id)
    assert.deepEqual(
      shelf.books.map((book) => book.hasFile),
      [true, true, false, false, false]
    )

    // Covers come from the first page when no provider supplied one.
    const cover = async (path, status = 200) => {
      const res = await fetch(base + path, { headers: { Authorization: 'Bearer ' + viewer.token } })
      assert.equal(res.status, status, path)
      const image = Buffer.from(await res.arrayBuffer())
      if (status === 200) assert.equal(image.subarray(0, 2).toString('hex'), 'ffd8', path)
    }
    const page = (path, ...rest) =>
      execFileSync('ffmpeg', [
        '-v',
        'error',
        '-f',
        'lavfi',
        '-i',
        'color=teal:s=600x900',
        ...rest,
        '-frames:v',
        '1',
        path,
      ])
    const shelfDir = join(env.HAMSTER_MEDIA_ROOT, 'shelf')
    await cover(shelf.books[0].coverUrl, 404)
    const pages = join(env.HAMSTER_DOWNLOAD_ROOT, 'pages')
    await mkdir(pages)
    page(join(pages, '01 [a].jpg'))
    page(join(pages, '02.png'))
    for (const [ext, format] of [
      ['cbz', 'zip'],
      ['cb7', '7zip'],
    ]) {
      const [file] = (
        await db.query('SELECT id,relative_path AS path FROM book_files WHERE book_id=$1', [
          shelf.books[1].id,
        ])
      ).rows
      await rm(join(shelfDir, file.path))
      const path = 'Night Post 002.' + ext
      execFileSync('bsdtar', ['--format', format, '-cf', join(shelfDir, path), '-C', pages, '.'])
      await db.query('UPDATE book_files SET id=gen_random_uuid(),relative_path=$2 WHERE id=$1', [
        file.id,
        path,
      ])
      await cover('/api/v1/playback/artwork/books/' + shelf.books[1].id)
      const { bookFile } = await api('books/' + shelf.books[1].id)
      // The list of issues names the same file, so each issue can offer the reader.
      const listed = (await api('authors/' + series.id)).books[1].file
      assert.deepEqual(listed, { id: bookFile.id, path })
      const reader = 'playback/book/' + bookFile.id + '/pages'
      assert.deepEqual(await api(reader, undefined, 'GET', 200, viewer.token), { pages: 2 })
      const scan = await fetch(base + '/api/v1/' + reader + '/2', {
        headers: { Authorization: 'Bearer ' + viewer.token },
      })
      assert.equal(scan.headers.get('content-type'), 'image/png')
      assert.equal(scan.headers.get('cache-control'), 'private, max-age=86400, immutable')
      assert.deepEqual(Buffer.from(await scan.arrayBuffer()), await readFile(join(pages, '02.png')))
      assert.equal((await fetch(base + '/api/v1/' + reader + '/1')).status, 401)
      // The page number is the position. Finishing the issue removes it.
      const place = { userId: viewer.user.id, kind: 'book', id: bookFile.id, transcode: false }
      await api('user/resume', { ...place, start: 2 }, 'PUT', 204, viewer.token)
      const [reading] = await api('user/resume', undefined, 'GET', 200, viewer.token)
      assert.deepEqual(
        [reading.kind, reading.start, reading.section, reading.item, reading.duration],
        ['book', 2, 'books', shelf.books[1].id, null]
      )
      await api('user/resume', { ...place, start: 0 }, 'PUT', 204, viewer.token)
      assert.deepEqual(await api('user/resume', undefined, 'GET', 200, viewer.token), [])
    }
    // An EPUB opens chapter by chapter, and its place comes with a percentage.
    {
      const [file] = (
        await db.query('SELECT id,relative_path AS path FROM book_files WHERE book_id=$1', [
          shelf.books[1].id,
        ])
      ).rows
      await rm(join(shelfDir, file.path))
      const source = fileURLToPath(new URL('epub/book', import.meta.url))
      const members = ['mimetype', 'META-INF', 'OEBPS']
      const path = 'Night Post 002.epub'
      execFileSync('bsdtar', [
        ...['--format', 'zip', '-cf', join(shelfDir, path)],
        ...['-C', source, ...members],
      ])
      await db.query('UPDATE book_files SET id=gen_random_uuid(),relative_path=$2 WHERE id=$1', [
        file.id,
        path,
      ])
      const { bookFile } = await api('books/' + shelf.books[1].id)
      const reader = 'playback/book/' + bookFile.id + '/epub'
      const book = await api(reader, undefined, 'GET', 200, viewer.token)
      assert.deepEqual(
        book.contents.map((entry) => [entry.title, entry.chapter, entry.depth]),
        [
          ['Cover', 0, 0],
          ['The Quiet Harbour', 1, 0],
          ['Evening', 1, 1],
          ['Storm', 2, 1],
          ['Notes', 3, 0],
        ]
      )
      const member = (path) => path.split('/').map(encodeURIComponent).join('/')
      const get = (path) =>
        fetch(base + '/api/v1/' + reader + path, {
          headers: { Authorization: 'Bearer ' + viewer.token },
        })
      const chapter = await get('/text/' + member(book.chapters[2].path))
      // Markup never leaves in a form a browser would run.
      assert.equal(chapter.headers.get('content-type'), 'application/json')
      assert.match((await chapter.json()).text, /The text of the storm survives/)
      const map = await get('/image/OEBPS/images/map.svg')
      assert.equal(map.headers.get('content-type'), 'image/svg+xml')
      assert.match(map.headers.get('content-security-policy'), /default-src 'none'.*sandbox/)
      await map.arrayBuffer()
      for (const outside of ['..%2F..%2Fetc%2Fpasswd', '%2Fetc%2Fpasswd', 'OEBPS%2F..%2Fmimetype'])
        assert.equal((await get('/text/' + outside)).status, 404)
      assert.equal((await fetch(base + '/api/v1/' + reader)).status, 401)
      const place = { userId: viewer.user.id, kind: 'book', id: bookFile.id, transcode: false }
      const mark = { ...place, start: 42, duration: 100, place: '1:1204' }
      await api('user/resume', mark, 'PUT', 204, viewer.token)
      const [reading] = await api('user/resume', undefined, 'GET', 200, viewer.token)
      assert.deepEqual([reading.start, reading.duration, reading.place], [42, 100, '1:1204'])
      await api('user/resume', { ...mark, place: '1:x' }, 'PUT', 400, viewer.token)
      // A month later, playing something else keeps the exact place for another device.
      await db.query(
        `UPDATE users SET preferences=jsonb_set(preferences,'{resume,0,at}',to_jsonb(now()-interval '31 days'))
          WHERE id=$1`,
        [viewer.user.id]
      )
      const other = await db.query('SELECT id FROM book_files WHERE id<>$1 LIMIT 1', [bookFile.id])
      const unrelated = { ...place, id: other.rows[0].id }
      await api('user/resume', { ...unrelated, start: 2 }, 'PUT', 204, viewer.token)
      const device = await api('login', { email: viewer.user.email, password })
      assert.notEqual(device.token, viewer.token)
      const reopened = await api('user/resume', undefined, 'GET', 200, device.token)
      const kept = reopened.find((row) => row.id === bookFile.id)
      assert.deepEqual([kept?.start, kept?.place, kept?.hidden], [42, '1:1204', true])
      assert.deepEqual(await api('user/resume'), [])
      // Cleared there, it is gone for both sessions. The book, its file and other readers are not.
      const admin = { ...mark, userId: (await api('me')).id, place: '2:7' }
      await api('user/resume', admin, 'PUT', 204)
      await api('user/resume', { ...place, start: 0 }, 'PUT', 204, device.token)
      for (const session of [viewer.token, device.token]) {
        const rows = await api('user/resume', undefined, 'GET', 200, session)
        assert.deepEqual(rows.map((row) => row.id), [unrelated.id])
      }
      assert.equal((await api('user/resume'))[0].place, '2:7')
      // The first session still had the book open. What it sends from before is refused.
      const late = (known) =>
        fetch(base + '/api/v1/user/resume', {
          method: 'PUT',
          headers: { Authorization: 'Bearer ' + viewer.token, 'Content-Type': 'application/json' },
          body: JSON.stringify({ ...mark, known }),
        })
      const refused = await late('')
      assert.equal(refused.status, 409)
      const clearing = await refused.json()
      assert(clearing.age >= 0 && clearing.age < 60000)
      assert.equal((await api('user/resume', undefined, 'GET', 200, device.token)).length, 1)
      // Pages turned since then are saved.
      assert.equal((await late(clearing.cleared)).status, 204)
      const [resumed] = await api('user/resume', undefined, 'GET', 200, device.token)
      assert.equal(resumed.place, '1:1204')
      await api('user/resume', { ...place, start: 0 }, 'PUT', 204, device.token)
      // A first save may still be on its way when the book is cleared. Clearings last 30 days.
      const forget = (days) =>
        db.query(
          `UPDATE users SET preferences=jsonb_set(preferences,'{clearedPlaces}',CASE WHEN $2::int IS NULL THEN '{}'
            ELSE jsonb_build_object($3::text,now()-make_interval(days=>$2::int)) END) WHERE id=$1`,
          [viewer.user.id, days, bookFile.id]
        )
      await forget(null)
      await api('user/resume', { ...place, start: 0 }, 'PUT', 204, device.token)
      assert.equal((await late('')).status, 409)
      await forget(29)
      assert.equal((await late('')).status, 409)
      await forget(31)
      await api('user/resume', { ...unrelated, start: 3 }, 'PUT', 204, device.token)
      const { rows: kept30 } = await db.query(
        "SELECT preferences->'clearedPlaces' AS cleared FROM users WHERE id=$1",
        [viewer.user.id]
      )
      assert.deepEqual(kept30[0].cleared, {})
      assert.equal((await late('')).status, 204)
      await api('user/resume', { ...place, start: 0 }, 'PUT', 204, device.token)
      await api('user/resume', { ...admin, start: 0, place: undefined }, 'PUT', 204)
      assert.equal((await api('books/' + shelf.books[1].id)).bookFile.id, bookFile.id)
      await stat(join(shelfDir, path))
      await api('user/resume', { ...unrelated, start: 0 }, 'PUT', 204, viewer.token)
      await api('user/resume', { ...place, start: 0 }, 'PUT', 204, viewer.token)
      assert.deepEqual(await api('user/resume', undefined, 'GET', 200, viewer.token), [])
    }
    await rm(pages, { recursive: true })
    assert.equal(shelf.imageUrl, '/api/v1/playback/artwork/authors/' + series.id)

    // Magazines are dated and can be removed while empty.
    const magazine = await api(
      'editions/series',
      { kind: 'magazine', title: 'Garden Weekly', rootFolderId },
      'POST',
      201
    )
    const dated = await api(`authors/${magazine.id}/issues/available`)
    assert.deepEqual(
      dated.issues.map((row) => row.issue),
      ['2026-12-24', '2026-12-17']
    )
    await api('editions/series/' + magazine.id, { confirm: true }, 'DELETE', 200)
    await api('editions/series/' + series.id, { confirm: true }, 'DELETE', 409)

    // An audiobook keeps its parts and playback position.
    const audiobook = await api(
      'editions/audiobooks',
      {
        title: 'Long Road',
        author: 'Ann Lee',
        rootFolderId,
      },
      'POST',
      201
    )
    assert.deepEqual(await accepted('books/' + audiobook.id), [releases[6]])
    const tone = (path) =>
      execFileSync(
        'ffmpeg',
        [
          '-loglevel',
          'error',
          '-f',
          'lavfi',
          '-i',
          'sine=d=2',
          '-f',
          'lavfi',
          '-i',
          'color=teal:s=300x300:d=1',
          '-map',
          '0:a',
          '-map',
          '1:v',
          '-frames:v',
          '1',
          '-c:v',
          'mjpeg',
          '-disposition:v',
          'attached_pic',
          path,
        ],
        {
          timeout: 15000,
        }
      )
    await download('Long Road', [
      ['01 - Long Road.mp3', tone],
      ['02 - Long Road.mp3', tone],
    ])
    assert.equal(await importPack('audiobook', audiobook.id, 'Long Road'), 2)
    const book = await api('books/' + audiobook.id)
    assert.deepEqual(
      book.audioFiles.map((file) => file.part),
      [1, 2]
    )
    await cover(book.coverUrl)
    const headers = { Authorization: 'Bearer ' + viewer.token, Range: 'bytes=0-9' }
    const audio = await fetch(base + '/api/v1/playback/audiobook/' + book.audioFiles[1].id, {
      headers,
    })
    assert.equal(audio.status, 206)
    assert.match(audio.headers.get('content-type'), /^audio\//)
    await audio.arrayBuffer()
    const mark = {
      userId: viewer.user.id,
      kind: 'audiobook',
      id: book.audioFiles[1].id,
      start: 1,
      transcode: false,
    }
    await api('user/resume', mark, 'PUT', 204, viewer.token)
    const [position] = await api('user/resume', undefined, 'GET', 200, viewer.token)
    assert.equal(position.title, 'Long Road · Part 2')
    assert.equal(position.section, 'books')

    // Anime counts episodes across seasons, optionally under another title.
    const { rows } = await db.query(
      `WITH s AS (INSERT INTO tv_shows(title,root_folder_id,created_at) VALUES('Aoi Minato',$1,now()) RETURNING id),
        n AS (INSERT INTO seasons(tv_show_id,season_number,created_at) SELECT id,g,now() FROM s,generate_series(1,2) g
          RETURNING id,tv_show_id,season_number)
      INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,created_at)
      SELECT tv_show_id,id,season_number,g,now() FROM n,generate_series(1,24) g
      RETURNING id,tv_show_id,season_number,episode_number`,
      [await folder('tv', 'shows')]
    )
    const episode = rows.find((row) => row.season_number === 2 && row.episode_number === 3)
    const path = `tvshows/${episode.tv_show_id}/episodes/${episode.id}`
    assert.deepEqual(await accepted(path), [])
    const anime = { seriesType: 'anime', alternateTitles: ['Blue Harbor'] }
    await api(`tvshows/${episode.tv_show_id}/series-type`, anime, 'PUT')
    assert.deepEqual(await accepted(path), [releases[0]])

    const video = await api(
      'editions/music-videos',
      {
        title: 'Low Tide',
        artist: 'Mara',
        rootFolderId: await folder('movies', 'clips'),
      },
      'POST',
      201
    )
    const clip = await api('movies/' + video.id)
    assert.deepEqual([clip.kind, clip.title], ['music_video', 'Mara - Low Tide'])
    console.log('Passed comics, magazines, reader pages, audiobooks, covers, anime numbering and music videos')
  } finally {
    mock.close()
  }
}
