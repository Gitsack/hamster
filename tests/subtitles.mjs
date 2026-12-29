// Subtitle provider setup, search, download and timing through the real server. The
// provider is a folder, so no request leaves the machine and no quota is spent.
import assert from 'node:assert/strict'
import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'

const srt = (text) => '1\n00:00:00,200 --> 00:00:00,900\n' + text + '\n'

export async function checkSubtitles(api, base, env, viewer, admin, file, video) {
  const folder = env.HAMSTER_SUBTITLE_FIXTURES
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
  await mkdir(folder)
  const release = video.split('/').pop().replace(/\.\w+$/, '')
  await writeFile(
    join(folder, 'found.json'),
    JSON.stringify([
      { id: 'other', language: 'eng', release: 'Bright.River.HDTV' },
      { id: 'german', language: 'ger', release },
      { id: 'page', language: 'ger', release: 'Broken' },
    ])
  )
  await writeFile(join(folder, 'quota.json'), JSON.stringify({ remaining: 2, total: 20 }))
  await writeFile(join(folder, 'german.srt'), srt('Hallo Fluss<script>'))
  await writeFile(join(folder, 'page.srt'), '<html>Not found</html>')
  await writeFile(join(folder, 'other.srt'), srt('Hello river'))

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
  const account = { provider: 'fixtures', credentials: { username: 'u' }, members: false }
  await member(settings, account, 'PUT', 403)
  await api(settings, account, 'PUT', 422)
  account.credentials.apiKey = 'wrong'
  const saved = await api(settings, account, 'PUT')
  assert.ok(!JSON.stringify(saved).includes('wrong'))
  assert.match(await refusal(settings + '/test', 502, {}, admin), /rejected the sign-in/)
  account.credentials.apiKey = 'top-secret'
  await api(settings, account, 'PUT')
  // Blank fields keep what is stored.
  await api(settings, { ...account, credentials: {} }, 'PUT')
  assert.ok(!JSON.stringify(await api(settings)).includes('top-secret'))
  assert.equal((await api(settings + '/test', {})).quota.remaining, 2)
  await member(path + '/search', undefined, 'GET', 403)
  await api(settings, { ...account, credentials: {}, members: true }, 'PUT')
  assert.equal((await member('subtitles/options')).canAdd, true)

  const found = await member(path + '/search')
  assert.deepEqual(
    found.results.map((r) => [r.id, r.language, r.match]),
    [
      ['german', 'de', 'release'],
      ['page', 'de', 'title'],
      ['other', 'en', 'title'],
    ]
  )
  assert.equal(found.quota.remaining, 2)
  await member(path + '/search', { id: 'unlisted' }, 'POST', 409)
  // Two taps at once cost one download.
  const [first, second] = await Promise.all([
    member(path + '/search', { id: 'german' }),
    member(path + '/search', { id: 'german' }),
  ])
  assert.equal(first.track, second.track)
  assert.match(await refusal(path + '/search', 422, { id: 'page' }), /no readable/)
  assert.equal(JSON.parse(await readFile(join(folder, 'quota.json'))).remaining, 0)
  assert.match(await refusal(path + '/search', 429, { id: 'other' }), /used up/)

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
