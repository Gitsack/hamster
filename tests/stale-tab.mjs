import assert from 'node:assert/strict'
import pg from 'pg'

/** Two people, one browser: a page left open for the first one sends its changes with the next one's cookie. */
export async function checkStaleTab(api, base, database, password) {
  const db = new pg.Client({ connectionString: database })
  await db.connect()
  const send = async (cookie, session, path, body, method = 'PUT', headers = {}) => {
    const response = await fetch(base + '/api/v1/' + path, {
      method,
      headers: {
        'X-Hamster': '1',
        ...(body && { 'Content-Type': 'application/json' }),
        ...(cookie && { cookie }),
        ...(session && { 'X-Hamster-Session': session }),
        ...headers,
      },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(15000),
    })
    return { status: response.status, cookie: response.headers.get('set-cookie'), text: await response.text() }
  }
  const signIn = async (email) => {
    const answer = await send(null, null, 'login', { email, password }, 'POST')
    const { user } = JSON.parse(answer.text)
    assert.ok(user.session)
    const cookie = answer.cookie.split(';')[0]
    assert.ok(!cookie.includes(user.session), 'The name is not the secret')
    assert.equal(JSON.parse((await send(cookie, null, 'me', undefined, 'GET')).text).session, user.session)
    return { id: user.id, cookie, session: user.session }
  }
  const film = (n) => 'movie/' + (970000000 + n)
  const details = (n) => ({ title: 'Stale ' + n, year: 2020, genres: [] })
  // Everything these changes could touch, of everyone.
  const stored = async () =>
    (
      await db.query(`SELECT u.email,u.full_name,u.password,u.preferences,
        (SELECT json_agg(f ORDER BY f.title) FROM recommendation_feedback f WHERE f.user_id=u.id) list,
        (SELECT json_agg(w ORDER BY w.item_id) FROM user_watched w WHERE w.user_id=u.id) watched,
        (SELECT count(*)::int FROM hamster_sessions s WHERE s.user_id=u.id) sessions
        FROM users u ORDER BY u.email`)
    ).rows
  try {
    for (const [name, email] of [['Sam', 'stale-sam@example.test'], ['Kim', 'stale-kim@example.test']])
      await api('users', { email, password, fullName: name, isAdmin: false }, 'POST', 201)
    const sam = await signIn('stale-sam@example.test')
    const kim = await signIn('stale-kim@example.test')
    assert.notEqual(sam.session, kim.session)

    // Both have one title saved and one requested, so every change would find something to change.
    for (const { cookie, session } of [sam, kim]) {
      for (const n of [1, 2])
        assert.equal((await send(cookie, session, 'watchlist/' + film(n), details(n))).status, 204)
      assert.equal((await send(cookie, session, 'me/requests/' + film(2), {})).status, 204)
    }
    const changes = [
      ['user/profile', { fullName: 'Sam', librarySorts: {} }],
      ['watchlist/' + film(3), details(3)],
      ['watchlist/' + film(1), undefined, 'DELETE'],
      ['me/requests/' + film(1), {}],
      ['me/requests/' + film(2), undefined, 'DELETE'],
      ['for-you/feedback', { mediaType: 'movie', externalId: '970000004', action: 'skipped', ...details(4) }, 'POST'],
      ['user/password', { currentPassword: password, newPassword: password + '-2' }],
      ['user/household', {}, 'POST'],
      ['logout', {}, 'POST'],
    ]
    const before = await stored()
    for (const [path, ...change] of changes)
      for (const [now, page] of [[kim, sam], [sam, kim], [kim, { session: 'local:' + kim.id }], [kim, { session: 'x' }]]) {
        const refused = await send(now.cookie, page.session, path, ...change)
        assert.equal(refused.status, 412, path)
        assert.equal(refused.cookie, null, path)
      }
    assert.deepEqual(await stored(), before, 'Nobody’s data or session changed')

    // The same person in a new session: the old name is refused, the new one is not.
    const again = await signIn('stale-sam@example.test')
    const [, ...rename] = changes[0]
    assert.equal((await send(again.cookie, sam.session, 'user/profile', ...rename)).status, 412)
    assert.equal((await send(again.cookie, again.session, 'user/profile', ...rename)).status, 200)
    // The first session is another browser of the same person, and still works there.
    assert.equal((await send(sam.cookie, sam.session, 'watchlist/' + film(3), details(3))).status, 204)

    // Clients that name no session work as before, with a cookie or a token.
    assert.equal((await send(kim.cookie, null, 'watchlist/' + film(3), details(3))).status, 204)
    const { token } = await api('login', { email: 'stale-kim@example.test', password })
    const bearer = { Authorization: 'Bearer ' + token }
    assert.equal((await send(null, null, 'watchlist/' + film(3), undefined, 'DELETE', bearer)).status, 204)
    assert.equal((await send(null, sam.session, 'watchlist/' + film(1), undefined, 'DELETE', bearer)).status, 412)
    const list = (await stored()).find((row) => row.email === 'stale-kim@example.test').list
    assert.deepEqual(list.map((row) => [row.title, row.action]), [['Stale 1', 'interested'], ['Stale 2', 'requested']])

    // A trusted network has no cookie. Its pages belong to the account that was chosen when they opened.
    const choose = (userId) => api('settings/network-access', { enabled: true, userId }, 'PUT')
    const network = async () => JSON.parse((await send(null, null, 'me', undefined, 'GET')).text)
    await choose(sam.id)
    const samLocal = await network()
    assert.deepEqual([samLocal.id, samLocal.localAccess, samLocal.session], [sam.id, true, 'local:' + sam.id])
    const save = async (session, status, fullName) => {
      const answers = [
        await send(null, session, 'user/profile', { fullName, librarySorts: {} }),
        await send(null, session, 'watchlist/' + film(5), details(5)),
        await send(null, session, 'watchlist/' + film(5), undefined, 'DELETE'),
        await send(null, session, 'watchlist/' + film(6), details(6)),
      ]
      assert.deepEqual(answers.map((answer) => answer.status), status)
    }
    const row = async (email) => (await stored()).find((row) => row.email === email)
    const [saved, refused] = [[200, 204, 204, 204], [412, 412, 412, 412]]
    await save(samLocal.session, saved, 'Sam at home')
    const samRow = await row('stale-sam@example.test')
    assert.equal(samRow.full_name, 'Sam at home')
    assert.ok(samRow.list.some((entry) => entry.title === 'Stale 6'))
    await choose(kim.id)
    const kimLocal = await network()
    assert.deepEqual([kimLocal.id, kimLocal.session], [kim.id, 'local:' + kim.id])
    const unchanged = await stored()
    // The page of Sam, one from before names had an account, and one of a session with a cookie.
    for (const old of [samLocal.session, 'local', sam.session]) await save(old, refused, 'Sam at home')
    assert.deepEqual(await stored(), unchanged, 'The old page changed neither account')
    await save(kimLocal.session, saved, 'Kim at home')
    const kimRow = await row('stale-kim@example.test')
    assert.equal(kimRow.full_name, 'Kim at home')
    assert.ok(kimRow.list.some((entry) => entry.title === 'Stale 6'))
    assert.deepEqual(await row('stale-sam@example.test'), samRow)
    // Chosen again, Sam's first page saves again.
    await choose(sam.id)
    await save(samLocal.session, saved, 'Sam')
    await api('settings/network-access', { enabled: false }, 'PUT')

    // A late answer to a sign-out must not take the cookie of whoever signed in meanwhile.
    const out = await send(sam.cookie, sam.session, 'logout', {}, 'POST')
    assert.deepEqual([out.status, out.cookie], [204, null])
    assert.equal((await send(sam.cookie, null, 'me', undefined, 'GET')).status, 401)
    const plain = await send(again.cookie, null, 'logout', {}, 'POST')
    assert.equal(plain.status, 204)
    assert.match(plain.cookie, /^hamster_session=; Max-Age=0/)
  } finally {
    await api('settings/network-access', { enabled: false }, 'PUT')
    await db.query("DELETE FROM users WHERE email LIKE 'stale-%@example.test'")
    await db.end()
  }
}
