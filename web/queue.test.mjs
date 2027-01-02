import test from 'node:test'
import assert from 'node:assert/strict'
import {
  importStep,
  historyScope,
  historyFilter,
  titleHistoryParam,
  filterTransfers,
  transferCover,
  batchTargets,
  runBatch,
  canReplace,
  replaceLabel,
  duration,
} from './src/queue.ts'

const episode = {
  id: 'a',
  title: 'The.Harbor.BluRay',
  media: {
    tvShowId: 'show',
    tvShowTitle: 'The Harbor',
    seasonNumber: 2,
    episodeNumber: 3,
    episodeTitle: 'Autumn',
  },
  downloadClient: 'Bedroom',
  clientType: 'transmission',
  status: 'downloading',
  eta: 90,
  progress: 10,
}
const movie = {
  id: 'b',
  title: 'Blue',
  downloadClient: 'Office',
  clientType: 'sabnzbd',
  status: 'queued',
  eta: 12,
  progress: 0,
}
const paused = { ...episode, id: 'c', status: 'paused', eta: 2, progress: 75 }
const untracked = { ...episode, id: 'd', clientType: null, eta: 0, progress: 0 }
const queue = [episode, movie, paused, untracked]
const ids = (rows) => rows.map((row) => row.id)

test('filter on the episode, release and client together, then target only eligible visible jobs', () => {
  const found = filterTransfers(queue, '  autumn S02E03 BLURAY bed ', 'downloading', '')
  assert.deepEqual(ids(found), ['a', 'd'])
  assert.deepEqual(ids(batchTargets(found, 'pause')), ['a'])
  assert.deepEqual(ids(batchTargets(queue, 'pause')), ['a', 'b'])
  assert.deepEqual(ids(batchTargets(queue, 'resume')), ['c'])
  assert.deepEqual(
    batchTargets(
      [
        { ...episode, status: 'completed' },
        { ...episode, clientType: 'other' },
      ],
      'pause'
    ),
    []
  )
})

test('paused and unknown times come last and sorting preserves queue order in the cache', () => {
  assert.deepEqual(ids(filterTransfers(queue, '', '', 'eta')), ['b', 'a', 'c', 'd'])
  assert.deepEqual(ids(filterTransfers(queue, '', '', 'progress')), ['c', 'a', 'b', 'd'])
  assert.deepEqual(ids(filterTransfers(queue, '', '', 'title')), ['b', 'a', 'c', 'd'])
  assert.deepEqual(ids(queue), ['a', 'b', 'c', 'd'])
})

test('batch changes are sequential and stop at the first rejection with the exact partial count', async () => {
  const calls = []
  const send = async (endpoint) => {
    calls.push(endpoint)
    await Promise.resolve()
    if (endpoint === 'queue/b/pause') throw new Error('Client unavailable.')
  }
  await assert.rejects(
    runBatch([episode, movie, { ...movie, id: 'e' }], 'pause', send, () => false),
    /Paused 1 of 3.*Blue.*Client unavailable/
  )
  assert.deepEqual(calls, ['queue/a/pause', 'queue/b/pause'])
})

test('stopping after a command leaves subsequent transfers alone', async () => {
  const calls = []
  const send = async (endpoint) => calls.push(endpoint)
  const result = await runBatch(
    [paused, { ...paused, id: 'f' }],
    'resume',
    send,
    () => calls.length > 0
  )
  assert.deepEqual(calls, ['queue/c/resume'])
  assert.equal(result, 'Resumed 1 of 2 downloads.')
})

test('album downloads can use embedded artwork when no provider cover was recorded', () => {
  const album = { id: 'e', media: { albumId: 'album' } }
  assert.equal(transferCover(album), '/api/v1/playback/artwork/album')
  assert.equal(
    transferCover({ ...album, coverUrl: 'https://example.org/a.jpg' }),
    'https://example.org/a.jpg'
  )
  assert.equal(transferCover(episode), undefined)
})

test('history follows exact media and episode IDs across queue and history responses', () => {
  const tvShowId = 'c2b9ae06-346e-451f-9763-56b5c99041a2'
  const episodeId = '63d14ea6-3a7d-459d-bdbd-826de93fd548'
  const queueFilter = historyFilter({ id: 'job', media: { tvShowId }, episodeId })
  const historyEntryFilter = historyFilter({ id: 'event', media: { tvShowId, episodeId } })
  assert.equal(queueFilter, historyEntryFilter)
  assert.deepEqual(historyScope(new URLSearchParams(queueFilter)), {
    key: 'episodeId',
    label: 'Episode',
    param: 'episodeId=' + episodeId,
  })
  for (const key of ['movieId', 'bookId', 'albumId', 'tvShowId']) {
    const filter = historyFilter({ id: 'event', media: { [key]: tvShowId } })
    assert.equal(historyScope(new URLSearchParams(filter)).param, key + '=' + tvShowId)
  }
  assert.equal(historyScope(new URLSearchParams('movieId=not-a-uuid')), undefined)
  assert.equal(historyFilter({ id: 'job', title: 'One & Two' }), 'q=One+%26+Two')
})

test('transfer matching includes client and error text', () => {
  const failures = [
    { ...episode, status: 'failed', errorMessage: 'Unable to verify archive' },
    { ...movie, status: 'failed', errorMessage: 'Unable to verify archive' },
    { ...paused, status: 'failed', errorMessage: 'Connection timed out' },
  ]
  assert.deepEqual(ids(filterTransfers(failures, 'verify bedroom', '', '')), ['a'])
})

test('title history scopes seasons, episodes, albums and books', () => {
  const show = '0b1e3f52-8c0a-4d55-9a3e-2f1d6c7b8a90'
  const episode = '7c9e6679-7425-40de-944b-e07fc1f90ae7'
  const work = '3f2504e0-4f89-41d3-9a0c-0305e82c3301'
  assert.equal(titleHistoryParam('movies', show), 'movieId=' + show)
  assert.equal(titleHistoryParam('tvshows', show), 'tvShowId=' + show)
  assert.equal(
    titleHistoryParam('tvshows', show, { season: 0 }),
    'tvShowId=' + show + '&seasonNumber=0'
  )
  assert.equal(
    titleHistoryParam('tvshows', show, { season: 2, episodeId: episode }),
    'episodeId=' + episode
  )
  assert.equal(titleHistoryParam('artists', show), 'artistId=' + show)
  assert.equal(titleHistoryParam('artists', show, { workId: work }), 'albumId=' + work)
  assert.equal(titleHistoryParam('authors', show), 'authorId=' + show)
  assert.equal(titleHistoryParam('authors', show, { workId: work }), 'bookId=' + work)
  assert.equal(titleHistoryParam('books', work), 'bookId=' + work)
  // The full Activity page understands every scope the details sheet links to.
  for (const [param, label] of [
    ['tvShowId=' + show + '&seasonNumber=2', 'Season 2'],
    ['tvShowId=' + show + '&seasonNumber=0', 'Specials'],
    ['tvShowId=' + show + '&seasonNumber=x', 'TV show'],
    ['artistId=' + show, 'Artist'],
    ['authorId=' + show, 'Author'],
  ]) {
    const scope = historyScope(new URLSearchParams(param))
    assert.equal(scope.label, label)
    assert.equal(scope.param, label === 'TV show' ? 'tvShowId=' + show : param)
  }
})

test('failed and stalled transfers offer a replacement, others do not', () => {
  const failed = { ...movie, status: 'failed', severity: 'error', media: { movieId: 'm' } }
  assert.equal(canReplace(failed), true)
  assert.equal(canReplace({ ...failed, severity: 'warning' }), true)
  assert.equal(canReplace({ ...failed, severity: 'info' }), false)
  assert.equal(canReplace({ ...failed, eventType: 'download_failed' }), false)
  assert.ok(!canReplace(episode))
  assert.equal(canReplace({ ...episode, stalled: true }), true)

  assert.equal(replaceLabel(failed), 'Block and try another')
  assert.equal(
    replaceLabel({ ...failed, recovery: { outcome: 'none', message: '' } }),
    'Look again'
  )
  // An automatic attempt the client did not confirm has not blocked anything yet.
  assert.equal(
    replaceLabel({ ...failed, recovery: { outcome: 'kept', message: '' } }),
    'Block and try another'
  )
  // A season pack or an unlinked download has no single title to search for.
  assert.equal(replaceLabel({ ...episode, stalled: true }), 'Block release')
  assert.equal(
    replaceLabel({ ...episode, episodeId: 'e', stalled: true }),
    'Block and try another'
  )
})

test('durations read naturally', () => {
  const texts = [0, 1800, 3600, 7300, 86400, 200000].map(duration)
  assert.deepEqual(texts, ['1 minute', '30 minutes', '1 hour', '2 hours', '1 day', '2 days'])
})

test('a finished download names its next step', () => {
  const step = (code, stuck) =>
    importStep({ status: 'importing', stuck, import: code && { code, message: '' } })
  assert.deepEqual(step(), { action: 'import', blocked: false, files: true })
  assert.equal(step(undefined, true).blocked, true)
  // Files still being written need patience, not a person.
  assert.equal(step('settling').blocked, false)
  // Unless nothing happened since. The server says so after ten minutes.
  assert.deepEqual(step('settling', true), { action: 'import', blocked: true, files: true })
  assert.equal(step('choose').action, 'choose')
  assert.equal(step('pack').action, 'match')
  assert.equal(step('unlinked').action, 'manual')
  // Trying again cannot help while the library has the title.
  for (const code of ['exists', 'duplicate']) assert.equal(step(code).action, 'remove')
  for (const code of ['missing', 'folder', 'failed', 'gone', 'linked'])
    assert.deepEqual(step(code), { action: 'import', blocked: true, files: true })
})
