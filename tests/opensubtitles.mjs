// A stand-in for the OpenSubtitles.com API, so that tests never spend a real quota.
// Answers have the shape of the responses recorded in OpenSubtitles' own clients:
// https://github.com/opensubtitles/vlsub-opensubtitles-com/tree/main/tests/fixtures/raw
import { createServer } from 'node:http'
import { once } from 'node:events'

const srt = (text) => '1\n00:00:00,200 --> 00:00:39,000\n' + text + '\n'

/** One result. `file` is the ID a download asks for. */
export const subtitle = (file, language, release, more = {}) => ({
  id: String(file + 1000),
  type: 'subtitle',
  attributes: {
    subtitle_id: String(file + 1000),
    language,
    download_count: 10,
    hearing_impaired: false,
    foreign_parts_only: false,
    ai_translated: false,
    machine_translated: false,
    release,
    files: [{ file_id: file, cd_number: 1, file_name: release }],
    ...more,
  },
})

export async function startOpenSubtitles() {
  const state = {
    key: 'fixture-key',
    // Each account has its own quota.
    users: { river: { password: 'fixture-password', allowed: 20, used: 0 } },
    results: [],
    files: {},
    // What the next requests get instead of an answer: [path, status, body, headers].
    faults: [],
    searches: [],
    logins: 0,
    // Requests the real service would refuse or redirect.
    mistakes: [],
    // Whose token it is.
    tokens: new Map(),
  }
  const server = createServer(async (req, res) => {
    let text = ''
    for await (const chunk of req) text += chunk
    const url = new URL(req.url, 'http://localhost')
    const send = (status, body, headers = {}) => {
      res.writeHead(status, { 'Content-Type': 'application/json', ...headers })
      res.end(typeof body === 'string' ? body : JSON.stringify(body))
    }
    const fault = state.faults.findIndex(([path]) => url.pathname.startsWith(path))
    if (fault >= 0) return send(...state.faults.splice(fault, 1)[0].slice(1))
    if (url.pathname.startsWith('/file/')) {
      // The link is public. Credentials have no business there.
      if (req.headers['api-key'] || req.headers.authorization) state.mistakes.push('file headers')
      return send(200, state.files[url.pathname.slice(6)], { 'Content-Type': 'text/plain' })
    }
    if (!/^Hamster v\d+\.\d+\.\d+$/.test(req.headers['user-agent'] ?? '')) state.mistakes.push('user agent')
    if (req.headers['api-key'] !== state.key)
      return send(403, { message: 'You cannot consume this service' })
    const body = text && JSON.parse(text)
    const token = req.headers.authorization?.replace('Bearer ', '')
    const user = state.users[state.tokens.get(token)]
    const left = () => user.allowed - user.used
    switch (req.method + ' ' + url.pathname) {
      case 'POST /login': {
        state.logins++
        const known = Object.hasOwn(state.users, body.username) && state.users[body.username]
        if (!known || body.password !== known.password)
          return send(401, { message: 'Error, invalid username/password  ', status: 401 })
        const token = 'token-' + state.logins
        state.tokens.set(token, body.username)
        return send(200, {
          user: { allowed_downloads: known.allowed, vip: false },
          base_url: 'api.opensubtitles.com',
          token,
          status: 200,
        })
      }
      case 'DELETE /logout':
        if (!state.tokens.delete(token)) return send(401, { message: 'Unauthorized', status: 401 })
        return send(200, { message: 'token successfully destroyed', status: 200 })
      case 'GET /infos/user':
        if (!user) return send(401, { message: 'Unauthorized', status: 401 })
        return send(200, {
          data: {
            allowed_downloads: user.allowed,
            downloads_count: user.used,
            remaining_downloads: left(),
          },
        })
      case 'GET /subtitles': {
        const keys = [...url.searchParams.keys()]
        if (keys.join() !== [...keys].sort().join() || url.search !== url.search.toLowerCase())
          state.mistakes.push('query ' + url.search)
        const query = Object.fromEntries(url.searchParams)
        if (token) state.mistakes.push('search as a member')
        state.searches.push(query)
        const wanted = query.languages.split(',')
        const data = state.results.filter((r) =>
          wanted.includes(r.attributes.language.toLowerCase())
        )
        return send(200, { total_pages: 1, total_count: data.length, per_page: 50, page: 1, data })
      }
      case 'POST /download': {
        if (!user) return send(401, { message: 'You must be logged in to download', status: 401 })
        if (!(body.file_id in state.files)) return send(200, { message: 'Invalid file_id' })
        const period = {
          reset_time: '2 hours',
          reset_time_utc: new Date(Date.now() + 7190000).toISOString(),
        }
        if (left() <= 0)
          return send(406, {
            requests: user.used,
            remaining: 0,
            message: `You have downloaded your allowed ${user.allowed} subtitles for 24h.`,
            ...period,
          })
        user.used++
        return send(200, {
          link: `http://127.0.0.1:${server.address().port}/file/${body.file_id}`,
          file_name: body.file_id + '.srt',
          requests: user.used,
          remaining: left(),
          ...period,
        })
      }
    }
    state.mistakes.push(req.method + ' ' + url.pathname)
    send(404, { message: 'Not found' })
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  server.unref()
  return { url: 'http://127.0.0.1:' + server.address().port, state, srt }
}
