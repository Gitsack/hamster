// The member journey for a title the library has never seen: look it up, ask for it, wait
// for an administrator, find it approved. Called by fresh.mjs, with providers served locally.
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import { once } from 'node:events'
import { albumTracks } from './new-title.mjs'
import { folderAnswer } from './bulk-import.mjs'

const album = '0b6c4f8e-3c5a-4d3e-9a43-6c5b8d6a1f20'
const artist = { id: '5b11f4ce-a62d-471e-81fc-a69a8278c7da', name: 'The Atlas' }
const group = {
  'id': album,
  'title': 'Encore',
  'first-release-date': '2001-05-04',
  'artist-credit': [{ name: artist.name, artist }],
}
const movie = { id: 9001, title: 'Paper Moons', release_date: '2024-02-03', overview: 'A film.' }
const show = { id: 9002, name: 'Harbor Watch', first_air_date: '2023-01-01', overview: 'A show.' }
const answers = {
  '/tmdb/search/movie': { results: [movie] },
  '/tmdb/movie/9001': movie,
  '/tmdb/search/tv': { results: [show] },
  '/tmdb/tv/9002': { ...show, seasons: [{ season_number: 1 }, { season_number: 2 }] },
  '/tmdb/tv/9002/season/1': { episodes: [{ episode_number: 1, name: 'Tide' }] },
  '/tmdb/tv/9002/season/2': { episodes: [{ episode_number: 1, name: 'Ebb' }] },
  '/mb/release-group/': { 'release-groups': [group] },
  ['/mb/release-group/' + album]: group,
  '/mb/release': {
    releases: [
      {
        status: 'Official',
        media: [{ 'position': 1, 'track-count': 1, 'tracks': [{ position: 1, title: 'Encore' }] }],
      },
    ],
  },
  // Asked for by new-title.mjs.
  '/mb/release?7d0f3a52-9c1e-4c55-8b0a-6f1d2e3c4b01': albumTracks,
  '/ol/search.json': {
    docs: [
      {
        key: '/works/OL5W',
        title: 'Dune',
        author_name: ['Frank Herbert'],
        author_key: ['OL7A'],
        first_publish_year: 1965,
      },
    ],
  },
  '/ol/works/OL5W.json': {
    key: '/works/OL5W',
    title: 'Dune',
    authors: [{ author: { key: '/authors/OL7A' } }],
  },
  '/ol/authors/OL7A.json': { key: '/authors/OL7A', name: 'Frank Herbert' },
}

export async function startProviders() {
  const server = createServer((req, res) => {
    const { pathname, searchParams } = new URL(req.url, 'http://localhost')
    const own = folderAnswer(pathname, searchParams)
    // No answer at all.
    if (own?.hang) return
    if (own) {
      res.writeHead(own.status ?? 200, { 'Content-Type': 'application/json' })
      return res.end(JSON.stringify(own.body ?? {}))
    }
    const answer =
      answers[pathname + '?' + searchParams.get('release-group')] ?? answers[pathname]
    res.writeHead(answer ? 200 : 404, { 'Content-Type': 'application/json' })
    res.end(JSON.stringify(answer ?? {}))
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  server.unref()
  const base = 'http://127.0.0.1:' + server.address().port
  return {
    HAMSTER_TMDB_URL: base + '/tmdb',
    HAMSTER_MUSICBRAINZ_URL: base + '/mb',
    HAMSTER_OPENLIBRARY_URL: base + '/ol',
  }
}

const journeys = [
  ['movies', 'movie', '9001', 'Paper Moons'],
  ['tvshows', 'tv', '9002', 'Harbor Watch'],
  ['albums', 'album', album, 'Encore'],
  ['books', 'book', '/works/OL5W', 'Dune'],
]

export async function checkRequests(api, base, db, viewer, password) {
  const member = (path, body, method, expected) => api(path, body, method, expected, viewer.token)
  const lookup = (kind) => 'discovery/search?kind=' + kind + '&q=anything'
  const guest = await fetch(base + '/api/v1/' + lookup('movies'))
  assert.equal(guest.status, 401)
  // Without a TMDB key a member is sent to an administrator, not to settings they cannot open.
  const refused = await fetch(base + '/api/v1/' + lookup('movies'), {
    headers: { Authorization: 'Bearer ' + viewer.token },
  })
  assert.equal(refused.status, 422)
  assert.match((await refused.json()).error, /Ask an administrator/)
  await db.query(
    `INSERT INTO app_settings(key,value,created_at) VALUES('tmdbApiKey','"fixture"',now())
     ON CONFLICT(key) DO UPDATE SET value=excluded.value`
  )
  await db.query(
    `INSERT INTO root_folders(name,path,media_type,created_at)
     SELECT 'Requests '||m,'/requests/'||m,m,now() FROM unnest(ARRAY['tv','music','books']) m`
  )
  // Looking up is the only part of discovery members get.
  for (const kind of ['artists', 'authors']) await member(lookup(kind), undefined, 'GET', 403)
  await member('discovery/movies/' + album, undefined, 'GET', 403)
  await member('indexers/search?q=anything', undefined, 'GET', 403)

  const otherEmail = 'second-member@example.test'
  await api('users', { email: otherEmail, password, isAdmin: false }, 'POST', 201)
  const { token } = await api('login', { email: otherEmail, password })
  const other = (path, body, method, expected) => api(path, body, method, expected, token)

  for (const [section, media, id, title] of journeys) {
    const target = media + '/' + encodeURIComponent(id)
    const statusPath =
      'me/library/status?' + new URLSearchParams({ section, ids: id })
    const state = async (as) => (await as(statusPath)).items[id]
    const pending = async () =>
      (await api('requests/pending')).items.filter((item) => item.externalId === id)

    const [hit] = await member(lookup(section))
    assert.equal(hit.providerId, id)
    assert.equal(hit.title, title)
    assert.deepEqual(await api(lookup(section)), [hit], 'Operators get the same results')
    assert.equal(await state(member), undefined)

    const body = { title: hit.title, year: hit.year, posterUrl: hit.image ?? null, genres: [] }
    const add = { kind: section, rootFolderId: album, title: hit.title, providerId: id }
    await member('discovery', { ...add, creator: hit.creator }, 'POST', 403)
    const ask = async (as) => {
      await as('watchlist/' + target, body, 'PUT', 204)
      await as('me/requests/' + target, media === 'tv' ? { season: -1 } : {}, 'PUT', 204)
    }
    await ask(member)
    // Asking twice changes nothing.
    await member('watchlist/' + target, body, 'PUT', 409)
    await member('me/requests/' + target, {}, 'PUT', 404)
    assert.equal((await member('me/requests')).items.filter((i) => i.externalId === id).length, 1)
    const asked = await state(member)
    assert.deepEqual([asked.status, asked.request, asked.libraryId], ['requested', 'pending', null])
    // A request is private: another member may ask too, and the review counts both once.
    assert.equal(await state(other), undefined)
    await ask(other)
    const review = await pending()
    assert.equal(review.length, 1)
    assert.equal(review[0].votes, 2)
    assert.equal((await state(api)).status, 'requested')
    assert.equal((await state(api)).request, undefined)

    const item = review[0]
    const approval = {
      mediaType: media,
      externalId: id,
      id: item.id,
      season: item.season,
      title: item.title,
      year: item.year,
    }
    await member('requests/approve', approval, 'POST', 403)
    if (media === 'movie') {
      // A refusal reaches the member, who can withdraw it and ask again.
      const answer = { mediaType: media, externalId: id }
      await member('requests/decline', answer, 'POST', 403)
      await api('requests/decline', answer, 'POST', 204)
      assert.deepEqual(await pending(), [])
      assert.equal((await state(member)).request, 'declined')
      await member('me/requests/' + target, undefined, 'DELETE', 204)
      await member('me/requests/' + target, {}, 'PUT', 204)
      assert.equal((await state(member)).request, 'pending')
    }
    const added = await api('requests/approve', approval)
    assert.deepEqual(await pending(), [])
    const done = await state(member)
    assert.deepEqual([done.status, done.request, done.libraryId], ['requested', 'approved', added.id])
    const [mine] = (await member('me/requests')).items.filter((i) => i.externalId === id)
    assert.equal(mine.status, 'requested')
  }
  await db.query("DELETE FROM app_settings WHERE key='tmdbApiKey'")
  console.log('Passed member lookup, request, duplicate, decline and approval for all four libraries')
}
