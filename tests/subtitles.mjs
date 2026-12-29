// Subtitle provider setup, search, download, timing and removal through the real server.
// OpenSubtitles is a mock, so no request leaves the machine and no quota is spent.
import assert from 'node:assert/strict'
import { readFile, readdir, writeFile } from 'node:fs/promises'
import { dirname } from 'node:path'
import { subtitle } from './opensubtitles.mjs'

export async function checkSubtitles(api, base, { state, srt }, viewer, admin, file, video) {
  const member = (path, body, method, expected) => api(path, body, method, expected, viewer.token)
  const path = 'playback/movie/' + file + '/subtitles'
  const settings = 'settings/subtitle-provider'
  const refusal = async (route, status, body, session = viewer.token) => {
    const response = await fetch(base + '/api/v1/' + route, {
      method: body ? 'POST' : 'GET',
      headers: { 'Content-Type': 'application/json', Authorization: 'Bearer ' + session },
      body: body && JSON.stringify(body),
    })
    assert.equal(response.status, status)
    return (await response.json()).error
  }
  const text = async (track) => {
    const response = await fetch(base + '/api/v1/' + path + '/' + encodeURIComponent(track), {
      headers: { Authorization: 'Bearer ' + admin },
    })
    assert.equal(response.status, 200)
    assert.match(response.headers.get('content-type'), /^text\/vtt/)
    return response.text()
  }
  const release = video.split('/').pop().replace(/\.\w+$/, '')
  state.allowed = 4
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

  // Without a provider, files next to the video work and searching says what is missing.
  await writeFile(video.replace(/\.\w+$/, '.en.srt'), srt('Beside the video'))
  const files = (await readdir(dirname(video))).sort()
  const original = await readFile(video)
  const [beside] = await member(path)
  assert.equal(beside.source, 'sidecar')
  assert.equal(beside.language, 'en')
  assert.match(await text(beside.id), /Beside the video/)
  assert.equal((await member('subtitles/options')).canAdd, false)
  assert.match(await refusal(path + '/search', 409), /No subtitle provider/)

  await member(settings, undefined, 'GET', 403)
  const account = {
    provider: 'opensubtitles',
    credentials: { username: state.username, password: state.password },
    members: false,
  }
  await member(settings, account, 'PUT', 403)
  await api(settings, account, 'PUT', 422)
  account.credentials.apiKey = 'wrong-key'
  const saved = await api(settings, account, 'PUT')
  assert.ok(!JSON.stringify(saved).includes('wrong-key'))
  assert.match(await refusal(settings + '/test', 502, {}, admin), /rejected the sign-in/)
  account.credentials.apiKey = state.key
  account.credentials.password = 'wrong-password'
  await api(settings, account, 'PUT')
  assert.match(await refusal(settings + '/test', 502, {}, admin), /rejected the sign-in/)
  // A rejected login is not repeated at once.
  const logins = state.logins
  await refusal(settings + '/test', 502, {}, admin)
  assert.equal(state.logins, logins)
  account.credentials.password = state.password
  await api(settings, account, 'PUT')
  // Blank fields keep what is stored, and nothing secret comes back.
  await api(settings, { ...account, credentials: {} }, 'PUT')
  const shown = JSON.stringify([await api(settings), await api('subtitles/options')])
  assert.ok(!shown.includes(state.key) && !shown.includes(state.password))
  const { quota } = await api(settings + '/test', {})
  assert.deepEqual([quota.remaining, quota.total], [4, 4])
  await member(path + '/search', undefined, 'GET', 403)
  await member(path + '/search', { id: '3' }, 'POST', 403)
  await api(settings, { ...account, credentials: {}, members: true }, 'PUT')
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
  assert.equal(found.quota.remaining, 4)
  const query = state.searches.at(-1)
  assert.equal(query.languages, 'de,en')
  assert.ok(query.tmdb_id || query.imdb_id || query.query)
  assert.equal(state.used, 0, 'Searching is free')
  await member(path + '/search', { id: '99' }, 'POST', 409)

  // Two taps at once cost one download, also when the token has just expired.
  state.tokens.clear()
  const [first, second] = await Promise.all([
    member(path + '/search', { id: '3' }),
    member(path + '/search', { id: '3' }),
  ])
  assert.equal(first.track, second.track)
  assert.equal(state.used, 1)
  assert.equal(first.quota.remaining, 3)
  assert.match(await refusal(path + '/search', 404, { id: '7' }), /no longer has/)
  assert.match(await refusal(path + '/search', 422, { id: '4' }), /no readable/)
  assert.equal(state.used, 2)
  // A file that does not arrive was paid for. The next try uses the same link.
  state.faults = [['/file/', 503, 'Down']]
  assert.match(await refusal(path + '/search', 502, { id: '1' }), /has problems/)
  assert.equal(state.used, 3)
  const late = await member(path + '/search', { id: '1' })
  assert.equal(state.used, 3)
  assert.match(await text(late.track), /Hello river/)
  // The one who added it, or an administrator, takes it back.
  const added = path + '/' + encodeURIComponent(late.track)
  await member(added, undefined, 'DELETE', 204)
  await member(added, undefined, 'GET', 404)
  const again = await member(path + '/search')
  assert.deepEqual(
    again.results.filter((r) => r.track).map((r) => r.id),
    ['3']
  )
  // Used up elsewhere, for example by another program with the same account.
  state.used = 4
  assert.match(await refusal(path + '/search', 429, { id: '2' }), /used up\. More in about 2 hours/)
  assert.equal((await member(path + '/search')).quota.remaining, 0)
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
  assert.equal((await api(path))[0].offset, 0)
  // The media folder is exactly as it was.
  assert.deepEqual((await readdir(dirname(video))).sort(), files)
  assert.deepEqual(await readFile(video), original)
  // Removing the provider keeps what was added.
  await api(settings, undefined, 'DELETE')
  assert.equal((await member(path)).length, 2)
}
