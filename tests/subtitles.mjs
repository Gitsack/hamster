// Finding subtitles through the real server: sign-in, search, download, timing and removal,
// and that one member's account, quota and downloads stay out of reach of everyone else.
// OpenSubtitles is a mock, so no request leaves the machine and no quota is spent.
import assert from 'node:assert/strict'
import { readFile, readdir, writeFile } from 'node:fs/promises'
import { dirname } from 'node:path'
import { subtitle } from './opensubtitles.mjs'

export async function checkSubtitles(api, base, { state, srt }, viewer, admin, file, video) {
  const member = (path, body, method, expected) => api(path, body, method, expected, viewer.token)
  const path = 'playback/movie/' + file + '/subtitles'
  const settings = 'settings/subtitle-provider'
  const account = 'subtitles/account'
  const refusal = async (route, status, body, session = viewer.token) => {
    const response = await fetch(base + '/api/v1/' + route, {
      method: body ? 'POST' : 'GET',
      headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + session },
      body: body && JSON.stringify(body),
    })
    assert.equal(response.status, status)
    return (await response.json()).error
  }
  const text = async (track, session = viewer.token) => {
    const response = await fetch(base + '/api/v1/' + path + '/' + encodeURIComponent(track), {
      headers: { Authorization: 'Bearer ' + session },
    })
    assert.equal(response.status, 200)
    assert.match(response.headers.get('content-type'), /^text\/vtt/)
    return response.text()
  }
  const release = video.split('/').pop().replace(/\.\w+$/, '')
  const river = state.users.river
  river.allowed = 4
  const harbor = (state.users.harbor = { password: 'harbor-password', allowed: 2, used: 0 })
  const login = { username: 'river', password: river.password }
  state.results = [
    subtitle(1, 'en', 'Bright.River.HDTV'),
    subtitle(2, 'de', release, { ai_translated: true }),
    subtitle(3, 'de', release),
    subtitle(4, 'de', 'Broken'),
    subtitle(5, 'de', 'Two.Discs', { files: [{ file_id: 5 }, { file_id: 6 }] }),
    subtitle(7, 'de', 'Withdrawn', { hearing_impaired: true, foreign_parts_only: true }),
  ]
  state.files = {
    1: srt('Hello river'),
    2: srt('Hallo Maschine'),
    3: srt('Hallo Fluss<script>'),
    4: '<html>Not found</html>',
  }

  // While it is off, files next to the video work and searching says what is missing.
  await writeFile(video.replace(/\.\w+$/, '.en.srt'), srt('Beside the video'))
  const files = (await readdir(dirname(video))).sort()
  const original = await readFile(video)
  const [beside] = await member(path)
  assert.equal(beside.source, 'sidecar')
  assert.equal(beside.language, 'en')
  assert.match(await text(beside.id), /Beside the video/)
  assert.equal((await member('subtitles/options')).canAdd, false)
  for (const route of [path + '/search', account])
    assert.match(await refusal(route, 409), /Finding subtitles is off/)

  // Administrators only switch it on. There is nowhere to enter a key or a shared account.
  const on = { enabled: true, members: true }
  await member(settings, undefined, 'GET', 403)
  await member(settings, on, 'PUT', 403)
  await api(settings, { ...on, credentials: { apiKey: 'x' } }, 'PUT', 422)
  await api(settings, { ...on, members: false }, 'PUT')
  assert.equal((await member('subtitles/options')).canAdd, false)
  for (const [route, body] of [[path + '/search'], [path + '/search', { id: '3' }], [account], [account, login]])
    assert.match(await refusal(route, 403, body), /Only administrators/)
  assert.equal(state.logins, 0)
  const shown = JSON.stringify([await api(settings, on, 'PUT'), await api(settings), await api('subtitles/options')])
  assert.ok(!shown.includes(state.key))
  assert.equal((await member('subtitles/options')).canAdd, true)

  // The limit per second is waited out.
  state.faults = [['/subtitles', 429, { message: 'API rate limit exceeded' }, { 'Retry-After': '1' }]]
  const found = await member(path + '/search')
  assert.deepEqual(
    found.results.map((r) => [r.id, r.language, r.match, r.translated]),
    [
      ['3', 'de', 'release', false],
      ['2', 'de', 'release', true],
      ['4', 'de', 'title', false],
      ['7', 'de', 'title', false],
      ['1', 'en', 'title', false],
    ]
  )
  assert.equal(found.results[3].hearingImpaired && found.results[3].forced, true)
  const query = state.searches.at(-1)
  assert.equal(query.languages, 'de,en')
  assert.ok(query.tmdb_id || query.imdb_id || query.query)

  // Searching needs no account, adding needs the member's own.
  assert.deepEqual(await member(account), { username: null, quota: null })
  assert.match(await refusal(path + '/search', 409, { id: '3' }), /^Sign in to OpenSubtitles/)
  assert.equal(state.logins, 0)
  const wrong = { ...login, password: 'wrong-password' }
  assert.match(await refusal(account, 422, wrong), /not the email address/)
  // A rejected login is not repeated at once. Another password is tried.
  await refusal(account, 422, wrong)
  assert.equal(state.logins, 1)
  const own = await member(account, login)
  assert.deepEqual([own.username, own.quota.remaining, own.quota.total], ['river', 4, 4])
  assert.ok(!JSON.stringify(own).includes('token'))
  assert.equal((await member(account)).username, 'river')
  assert.equal((await api(account)).username, null, 'Not even an administrator shares it')
  await member(path + '/search', { id: '99' }, 'POST', 409)

  // A sign-in that ended over there is noticed, costs nothing and asks again.
  state.tokens.clear()
  assert.match(await refusal(path + '/search', 409, { id: '3' }), /Sign in again/)
  assert.equal((await member(account)).username, null)
  await member(account, login)
  // Two taps at once cost one download.
  const [first, second] = await Promise.all([
    member(path + '/search', { id: '3' }),
    member(path + '/search', { id: '3' }),
  ])
  assert.equal(first.track, second.track)
  assert.equal(river.used, 1)
  assert.equal(first.quota.remaining, 3)
  assert.match(await refusal(path + '/search', 404, { id: '7' }), /no longer has/)
  assert.match(await refusal(path + '/search', 422, { id: '4' }), /no readable/)
  assert.equal(river.used, 2)
  // A file that does not arrive was paid for. The next try uses the same link.
  state.faults = [['/file/', 503, 'Down']]
  assert.match(await refusal(path + '/search', 502, { id: '1' }), /has problems/)
  assert.equal(river.used, 3)
  const late = await member(path + '/search', { id: '1' })
  assert.equal(river.used, 3)
  assert.match(await text(late.track), /Hello river/)
  // It belongs to the one who added it. Not even an administrator sees it.
  const added = path + '/' + encodeURIComponent(late.track)
  for (const method of ['GET', 'DELETE']) await api(added, undefined, method, 404)
  await api(added + '/timing', { offset: 100 }, 'PUT', 404)
  assert.deepEqual((await api(path)).map((t) => t.source), ['sidecar'])
  assert.ok((await api(path + '/search')).results.every((r) => !r.track))
  await member(added, undefined, 'DELETE', 204)
  await member(added, undefined, 'GET', 404)
  const again = await member(path + '/search')
  assert.deepEqual(
    again.results.filter((r) => r.track).map((r) => r.id),
    ['3']
  )

  // Someone else signs in with their own account, pays for their own copy and keeps it.
  await api(account, { username: 'harbor', password: harbor.password })
  const theirs = await api(path + '/search', { id: '3' })
  assert.notEqual(theirs.track, first.track)
  assert.deepEqual([river.used, harbor.used, theirs.quota.remaining], [3, 1, 1])
  await member(path + '/' + encodeURIComponent(theirs.track), undefined, 'GET', 404)
  // Devices that use the member's account without signing in get neither.
  const { user } = await member('me').then((me) => ({ user: me.id }))
  await api('settings/network-access', { userId: user, enabled: true }, 'PUT')
  const device = (route, body) =>
    fetch(base + '/api/v1/' + route, {
      method: body ? 'POST' : 'GET',
      headers: { 'X-Hamster': '1', 'Content-Type': 'application/json' },
      body: body && JSON.stringify(body),
    })
  const shared = await device('me')
  assert.equal(shared.status, 200)
  assert.equal((await shared.json()).id, user)
  const options = await (await device('subtitles/options')).json()
  assert.deepEqual([options.canAdd, options.sharedDevice], [false, true])
  for (const [route, body] of [[account], [account, login], [path + '/search', { id: '3' }]]) {
    const response = await device(route, body)
    assert.equal(response.status, 403)
    assert.match((await response.json()).error, /shared Hamster account/)
  }
  assert.equal((await device(path + '/' + encodeURIComponent(first.track))).status, 404)
  assert.deepEqual((await (await device(path)).json()).map((t) => t.source), ['sidecar'])
  await api('settings/network-access', { enabled: false }, 'PUT')

  // Used up elsewhere, for example by another program with the same account.
  river.used = 4
  assert.match(await refusal(path + '/search', 429, { id: '2' }), /used up for today\. More in about 2 hours/)
  assert.equal((await member(account)).quota.remaining, 0)
  // Their quota is their own.
  assert.equal((await api(account)).quota.remaining, 1)
  assert.equal((await api(path + '/search', { id: '1' })).quota.remaining, 0)
  assert.match(await refusal(path + '/search', 429, { id: '2' }, admin), /used up/)
  const extra = (await api(path)).find((t) => t.source === 'added' && t.language === 'en')
  await api(path + '/' + encodeURIComponent(extra.id), undefined, 'DELETE', 204)
  // A blocked key is not the member's fault, and does not end their session.
  state.faults = [['/subtitles', 403, { message: 'You cannot consume this service' }]]
  assert.match(await refusal(path + '/search', 502), /does not accept this version/)
  assert.equal((await member(account)).username, 'river')
  // Signing out ends the session over there as well, and only this one.
  await member(account, undefined, 'DELETE', 204)
  assert.deepEqual([...state.tokens.values()], ['harbor'])
  assert.equal((await member(account)).username, null)
  assert.equal((await api(account)).username, 'harbor')
  state.faults = [['/subtitles', 500, 'Down']]
  assert.match(await refusal(path + '/search', 502), /has problems/)
  // A longer break is kept: the second request does not go out.
  state.faults = [['/subtitles', 429, {}, { 'Retry-After': '40' }]]
  assert.match(await refusal(path + '/search', 503), /asked for a break/)
  const searches = state.searches.length
  assert.match(await refusal(path + '/search', 503), /asked for a break/)
  assert.equal(state.searches.length, searches)
  assert.deepEqual(state.mistakes, [])

  const vtt = await text(first.track)
  assert.match(vtt, /^WEBVTT/)
  assert.match(vtt, /Hallo Fluss/)
  assert.ok(!vtt.includes('<script'))
  await member(path + '/' + encodeURIComponent(first.track) + '/timing', { offset: 700 }, 'PUT', 204)
  const mine = await member(path)
  assert.deepEqual(
    mine.map((t) => [t.source, t.language, t.offset]),
    [
      ['added', 'de', 700],
      ['sidecar', 'en', 0],
    ]
  )
  // The media folder is exactly as it was.
  assert.deepEqual((await readdir(dirname(video))).sort(), files)
  assert.deepEqual(await readFile(video), original)
  // Turned off, everyone keeps what they added.
  await api(settings, { ...on, enabled: false }, 'PUT')
  assert.equal((await member(path)).length, 2)
  assert.match(await text(theirs.track, admin), /Hallo Fluss/)
}
