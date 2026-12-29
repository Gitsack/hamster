// Answers to requests, from the library to a decrypted push message. Runs after
// requests.mjs, whose two members asked for the same movie, show, album and book.
import assert from 'node:assert/strict'
import { setTimeout as sleep } from 'node:timers/promises'
import { startPushService } from './push.mjs'

const second = 'second-member@example.test'
const contact = 'mailto:push@example.test'

export async function checkNotices(api, base, db, viewer, password, serve) {
  const signIn = async (email) => {
    const { token } = await api('login', { email, password })
    return (path, body, method, expected) => api(path, body, method, expected, token)
  }
  const phone = (path, body, method, expected) => api(path, body, method, expected, viewer.token)
  const laptop = await signIn(viewer.user.email)
  const other = await signIn(second)
  const notices = async (as) => (await as('me/notices')).items
  const texts = async (as) =>
    (await notices(as)).map((n) => [n.title, n.answer, ...n.seasons.map((s) => s.season)])
  const readAll = async (as) =>
    as('me/notices/read', { requests: (await notices(as)).flatMap((n) => n.requests) }, 'POST', 204)
  const one = async (sql, ...values) => (await db.query(sql, values)).rows[0]

  assert.equal((await fetch(base + '/api/v1/me/notices')).status, 401)
  // An earlier workflow requested and imported this one.
  assert.deepEqual(await texts(phone), [['River', 'ready']])
  await readAll(phone)
  assert.deepEqual(await texts(phone), [], 'Approval alone is no answer')

  const movie = (await one("SELECT id FROM movies WHERE title='Paper Moons'")).id
  const addMovie = async () => {
    const { id } = await one(
      `INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at)
       VALUES($1,'Paper Moons.mkv',1,now()) RETURNING id`,
      movie
    )
    await db.query('UPDATE movies SET has_file=true WHERE id=$1', [movie])
    return id
  }
  const file = await addMovie()
  const [ready] = await notices(phone)
  assert.equal(ready.answer, 'ready')
  assert.equal(ready.item, movie)
  assert.deepEqual([ready.play.kind, ready.play.files[0].id], ['movie', file])
  assert.deepEqual(await texts(laptop), [['Paper Moons', 'ready']])
  assert.deepEqual(await texts(other), [['Paper Moons', 'ready']])
  assert.deepEqual(await texts(api), [], 'An administrator does not see what others asked for')

  // Nobody can clear the notice of someone else, and nobody is told that it exists.
  await other('me/notices/read', { requests: ready.requests }, 'POST', 204)
  assert.equal((await notices(phone)).length, 1)
  await phone('me/notices/read', { requests: [{ ...ready.requests[0], marks: { x: 1 } }] }, 'POST', 422)
  await phone('me/notices/read', { requests: ready.requests }, 'POST', 204)
  assert.deepEqual(await texts(laptop), [], 'Read on every device of the account')
  assert.deepEqual(await texts(other), [['Paper Moons', 'ready']], 'Still new to the other member')

  // The file is replaced. Nothing is said again, and Play uses the new one.
  await db.query('DELETE FROM movie_files WHERE movie_id=$1', [movie])
  await db.query('UPDATE movies SET has_file=false WHERE id=$1', [movie])
  assert.deepEqual(await texts(phone), [])
  const replaced = await addMovie()
  assert.deepEqual(await texts(phone), [])
  const card = (await phone('me/notices')).requests['movie/9001']
  assert.equal(card.play.files[0].id, replaced)
  await readAll(other)

  // Declines carry the reason to the people who asked, and only to them.
  const target = 'movie/9100'
  const ask = async (as) => {
    await as('watchlist/' + target, { title: 'Long Night', genres: [] }, 'PUT', 204)
    await as('me/requests/' + target, {}, 'PUT', 204)
  }
  await ask(phone)
  const refusal = { mediaType: 'movie', externalId: '9100', reason: ' Only in German. ' }
  await api('requests/decline', { ...refusal, reason: 'x'.repeat(501) }, 'POST', 422)
  await api('requests/decline', refusal, 'POST', 204)
  const [declined] = await notices(laptop)
  assert.deepEqual([declined.answer, declined.reason], ['declined', 'Only in German.'])
  assert.ok(!JSON.stringify(await other('me/notices')).includes('German'))
  await readAll(phone)
  assert.equal((await laptop('me/notices')).requests['movie/9100'].reason, 'Only in German.')

  // Push is off until an administrator allows it.
  const push = await startPushService()
  assert.equal((await phone('me/push')).key, null)
  const phonePush = push.browser('phone')
  const laptopPush = push.browser('laptop')
  const add = (as, browser, showTitles, status = 204) =>
    as('me/push', { ...browser.subscription, showTitles }, 'PUT', status)
  await phone('settings/push', { enabled: true, contact }, 'PUT', 403)
  await api('settings/push', { enabled: true, contact: 'me' }, 'PUT', 422)
  await api('settings/push', { enabled: true, contact }, 'PUT')
  assert.deepEqual(await api('settings/push'), { enabled: true, contact }, 'The key stays secret')
  await add(phone, phonePush, false, 422)

  // The season is complete on disk before the server with background jobs starts.
  const show = (await one("SELECT id FROM tv_shows WHERE title='Harbor Watch'")).id
  const addEpisode = async (season, episode) => {
    await db.query(
      `WITH e AS (UPDATE episodes SET has_file=true WHERE tv_show_id=$1 AND season_number=$2
         AND episode_number=$3 RETURNING id,tv_show_id)
       INSERT INTO episode_files(episode_id,tv_show_id,relative_path,size_bytes,created_at)
       SELECT id,tv_show_id,'Harbor Watch S'||$2::int||'E'||$3::int||'.mkv',1,now()-interval '15 minutes' FROM e`,
      [show, season, episode]
    )
  }
  // Hamster waits until an import has been quiet for ten minutes. Let both members have
  // asked half an hour ago, so the files can be a quarter of an hour old.
  await db.query(`WITH f AS (
      UPDATE recommendation_feedback SET created_at=created_at-interval '30 minutes'
      WHERE media_type='tv' AND external_id='9002' AND action='requested' RETURNING id,user_id,created_at
    ), a AS (
      UPDATE request_answers SET asked_at=f.created_at FROM f WHERE request_id=f.id
    ) UPDATE users u SET preferences=jsonb_set(u.preferences::jsonb,ARRAY['requestNotes',f.id::text,'stamp'],
        to_jsonb(extract(epoch FROM f.created_at)::text)) FROM f WHERE u.id=f.user_id`)
  await db.query(
    `INSERT INTO app_settings(key,value,created_at) VALUES('tmdbApiKey','"fixture"',now())
     ON CONFLICT(key) DO UPDATE SET value=excluded.value`
  )
  await serve({ HAMSTER_JOBS: 'true', HAMSTER_PUSH_URL: push.origin })
  const { key } = await phone('me/push')
  assert.equal((await api('me/push')).key, key)
  await add(phone, phonePush, false)
  await add(laptop, laptopPush, true)
  assert.deepEqual(
    await phone('me/push/check', { endpoint: phonePush.subscription.endpoint }),
    { active: true, showTitles: false }
  )
  await phone('me/push/test', { endpoint: phonePush.subscription.endpoint }, 'POST', 204)
  assert.match((await phonePush.take(1, key))[0].body, /work on this device/)
  await other('me/push/test', { endpoint: phonePush.subscription.endpoint }, 'POST', 502)

  // A whole season arrives in one import: one notice and one message per device.
  await addEpisode(1, 1)
  assert.deepEqual(await texts(phone), [], 'Not called complete before the guide was read')
  await phonePush.take(0, key)
  await serve({}) // The guide of a new season is read when the jobs start, or within a minute.
  const [generic] = await phonePush.take(1, key)
  const [named] = await laptopPush.take(1, key)
  assert.equal(generic.body, 'One of your requests is ready.')
  assert.ok(!JSON.stringify(generic).includes('Harbor'))
  assert.equal(named.body, 'Harbor Watch: Season 1 is complete.')
  assert.equal(named.url, '/#/tvshows/' + show)
  assert.deepEqual(await texts(phone), [['Harbor Watch', 'complete', 1]])

  // The guide does not call the only episode of season 2 the last one.
  await addEpisode(2, 1)
  await serve({})
  assert.equal((await laptopPush.take(1, key))[0].body, 'Harbor Watch: Season 2 is ready to watch.')
  await phonePush.take(1, key)
  assert.deepEqual(await texts(phone), [['Harbor Watch', 'complete', 1, 2]], 'One row per title')
  const seasons = (await notices(phone))[0].seasons
  assert.deepEqual(seasons.map((s) => s.complete), [true, false])
  await readAll(phone)

  // Both seasons are imported again, and the server restarts: silence.
  await db.query('DELETE FROM episode_files WHERE tv_show_id=$1', [show])
  await db.query('UPDATE episodes SET has_file=false WHERE tv_show_id=$1', [show])
  await addEpisode(1, 1)
  await addEpisode(2, 1)
  await serve({})
  await sleep(2500)
  assert.deepEqual(await texts(laptop), [])
  await phonePush.take(0, key)
  await laptopPush.take(0, key)

  // The laptop changes hands. The next account that opens Hamster ends the old messages.
  const { endpoint } = laptopPush.subscription
  assert.equal((await other('me/push/check', { endpoint })).active, false)
  assert.equal((await laptop('me/push/check', { endpoint })).active, false)
  await add(other, laptopPush, true)
  // Turning push on sends nothing old, although the other member has not read these.
  assert.deepEqual(await texts(other), [['Harbor Watch', 'complete', 1, 2]])
  await laptopPush.take(0, key)
  await phone('me/push', { endpoint }, 'DELETE', 204)
  assert.equal((await other('me/push/check', { endpoint })).active, true, 'Only its owner removes it')

  // A busy push service gets another try. Declines never carry the reason.
  phonePush.device.busy = 1
  await phone('me/requests/' + target, undefined, 'DELETE', 204)
  await phone('me/requests/' + target, {}, 'PUT', 204)
  await api('requests/decline', refusal, 'POST', 204)
  const tries = await phonePush.take(2, key)
  assert.deepEqual(tries[0], tries[1])
  assert.equal(tries[0].body, 'One of your requests was answered.')
  assert.ok(!JSON.stringify(tries).includes('German'))
  await laptopPush.take(0, key)

  // The browser unsubscribed: its address is forgotten.
  phonePush.device.gone = true
  await phone('me/push/test', { endpoint: phonePush.subscription.endpoint }, 'POST', 502)
  const devices = async () => (await one('SELECT count(*)::int AS n FROM push_devices')).n
  assert.equal(await devices(), 1)
  // Signing out removes the browser. In-app notices stay.
  await other('me/push', { endpoint }, 'DELETE', 204)
  assert.equal(await devices(), 0)
  assert.equal((await notices(other)).length, 1)

  await db.query("DELETE FROM app_settings WHERE key='tmdbApiKey'")
  await serve({ HAMSTER_JOBS: 'false', HAMSTER_PUSH_URL: '' })
  console.log(
    'Passed request notices, read state across devices, account isolation, seasons, reimports and encrypted push delivery'
  )
}
