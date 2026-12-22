import test from 'node:test'
import assert from 'node:assert/strict'
import {
  historyScope,
  historyFilter,
  filterTransfers,
  transferCover,
  batchTargets,
  runBatch,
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
