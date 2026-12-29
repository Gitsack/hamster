// Called only by fresh.mjs on its newly created database and temporary media roots.
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { join } from 'node:path'
import { copyFile, utimes, readFile } from 'node:fs/promises'

export async function checkWorkflows(api, db, env, viewer, root, clip) {
  const member = (path, body, method, expected) => api(path, body, method, expected, viewer.token)
  let sends = 0
  const mock = createServer((req, res) => {
    if (req.method === 'POST') {
      sends++
      req.resume()
      res.end(JSON.stringify({ status: true, nzo_ids: ['fixture-receipt'] }))
    } else if (req.url.startsWith('/file')) res.end('<nzb/>')
    else
      res.end(
        '<rss><channel><item><title>River.2024.1080p.WEB</title><enclosure length="123" url="/file"/></item></channel></rss>'
      )
  })
  mock.listen(0, '127.0.0.1')
  await once(mock, 'listening')
  try {
    const { port } = mock.address()
    await db.query(
      "INSERT INTO indexers(name,type,settings,created_at) VALUES('Local source','newznab',$1,now())",
      [{ baseUrl: 'http://127.0.0.1:' + port, apiKey: 'fixture' }]
    )
    await db.query(
      "INSERT INTO download_clients(name,type,settings,created_at) VALUES('Local client','sabnzbd',$1,now())",
      [{ host: '127.0.0.1', port, apiKey: 'fixture' }]
    )
    const {
      rows: [{ id }],
    } = await db.query(
      `WITH p AS (INSERT INTO quality_profiles(name,media_type,cutoff,items,created_at)
      VALUES('Fixture','movies',5,'[{"id":5,"allowed":true}]',now()) RETURNING id)
      INSERT INTO movies(title,tmdb_id,year,quality_profile_id,root_folder_id,created_at)
      SELECT 'River','456789',2024,id,$1,now() FROM p RETURNING id`,
      [root]
    )
    await member('watchlist/movie/456789', { title: 'River', year: 2024 }, 'PUT', 204)
    assert.deepEqual((await api('requests/pending')).items, [])
    await member('me/requests/movie/456789', {}, 'PUT', 204)
    const approval = { title: 'River', year: 2024, id, externalId: '456789', mediaType: 'movie' }
    await member('requests/approve', approval, 'POST', 403)
    // Members ask through approval. Adding to the shared library directly stays admin-only.
    const direct = { kind: 'movies', rootFolderId: root, title: 'Not mine', providerId: '777' }
    await member('discovery', direct, 'POST', 403)
    assert.equal((await db.query("SELECT FROM movies WHERE title='Not mine'")).rowCount, 0)
    const seen = await member('me/library/status?section=movies&ids=456789,777')
    assert.deepEqual(seen.items['456789'], {
      status: 'requested',
      libraryId: id,
      downloadId: null,
      files: 0,
      total: 1,
      request: 'pending',
    })
    assert.equal(seen.items['777'], undefined)
    assert.equal(seen.defaults, null)
    assert.equal(
      (await api('me/library/status?section=movies&ids=456789')).defaults.rootFolderId,
      root
    )
    await member('automation', undefined, 'GET', 403)
    assert.equal((await api('requests/pending')).items[0].votes, 1)
    assert.equal((await api('requests/approve', approval)).id, id)
    assert.equal((await api('automation/preview', { itemId: id })).found, false)
    // The Missing page searches in manual mode, but never sends without a confirmation.
    await member('missing/search', { itemId: id }, 'POST', 403)
    await member('missing/cutoff?sections=movies&q=&offset=0&sort=', undefined, 'GET', 403)
    const wanted = await api('missing/search', { itemId: id })
    assert.equal(wanted.found, true, JSON.stringify(wanted))
    assert.equal(sends, 0)
    const listed = 'missing?sections=movies&q=River&offset=0&sort='
    assert.equal((await api(listed)).items[0].search.phase, 'suggested')
    assert.equal((await member(listed)).items[0].search, null)
    const { revision } = await api('automation')
    const rules = Object.fromEntries(
      ['movies', 'albums', 'books', 'tvshows'].map((k) => [
        k,
        { mode: k === 'movies' ? 'assisted' : 'manual', upgrades: false },
      ])
    )
    await api('automation', { revision, rules, confirmAutomatic: false }, 'PUT')
    const preview = await api('automation/preview', { itemId: id })
    assert.equal(preview.found, true, JSON.stringify(preview))
    assert.equal(sends, 0)
    const confirmation = { confirmToken: preview.confirmToken }
    assert.equal((await api('automation/confirm', confirmation)).grabbed, true)
    assert.equal(sends, 1)
    // The queue, header search and dashboard follow the member's own requests.
    const transfers = async () =>
      (await member('finder?q=River')).filter((hit) => hit.section === 'transfer')
    const [mine] = await member('queue')
    assert.equal(mine.title, 'River')
    assert.equal(mine.downloadClient, undefined)
    assert.equal((await transfers())[0].title, 'River')
    assert.equal((await api('queue'))[0].downloadClient, 'Local client')
    await member('me/requests/movie/456789', undefined, 'DELETE', 204)
    assert.deepEqual(await member('queue'), [])
    assert.deepEqual(await transfers(), [])
    assert.equal((await member('activity/counts')).active, 0)
    await member('me/requests/movie/456789', {}, 'PUT', 204)
    await member('requests/decline', { mediaType: 'movie', externalId: '456789' }, 'POST', 403)
    assert.equal((await api('automation/preview', { itemId: id })).found, false)
    const name = 'River.2024.mp4'
    const incoming = join(env.HAMSTER_DOWNLOAD_ROOT, name)
    await copyFile(clip, incoming)
    const settled = new Date(Date.now() - 120000)
    await utimes(incoming, settled, settled)
    // Simulate the client finishing the transfer, then exercise the actual importer.
    const {
      rows: [transfer],
    } = await db.query(
      `UPDATE downloads SET status='importing',progress=100,remaining_bytes=0,
      completed_at=now()-interval '2 minutes',output_path=$2 WHERE movie_id=$1 RETURNING id`,
      [id, incoming]
    )
    assert.equal((await api('queue/' + transfer.id + '/import', {})).filesImported, 1)
    assert.deepEqual(await readFile(join(env.HAMSTER_MEDIA_ROOT, name)), await readFile(incoming))
    assert.equal((await member('me/requests')).items[0].status, 'available')
    const file = (await api('movies/' + id)).movieFile.id
    const mark = { userId: viewer.user.id, kind: 'movie', id: file, start: 1, transcode: false }
    await member('user/resume', mark, 'PUT', 204)
    assert.deepEqual(await api('user/resume'), [])
    assert.equal((await member('user/resume'))[0].title, 'River')
    await member('user/resume', { ...mark, start: 0 }, 'PUT', 204)
    assert.deepEqual(await member('user/resume'), [])
    const watched = async (user) => (await user('user/watched')).movies.map((m) => m.id)
    await member('user/resume', { ...mark, start: 85, duration: 100 }, 'PUT', 204)
    assert.deepEqual(await watched(member), [])
    await member('user/resume', { ...mark, start: 90, duration: 100 }, 'PUT', 204)
    assert.deepEqual(await watched(member), [id])
    assert.deepEqual(await member('user/resume'), [])
    assert.deepEqual(await watched(api), [])
    const unwatch = { userId: viewer.user.id, kind: 'movie', ids: [id], watched: false }
    await api('user/watched', unwatch, 'PUT', 403)
    await member('user/watched', unwatch, 'PUT', 204)
    assert.deepEqual(await watched(member), [])
    console.log(
      'Passed private save, approval, assisted dispatch, local import, availability and playback isolation'
    )
  } finally {
    mock.close()
  }
}
