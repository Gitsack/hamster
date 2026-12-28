import test from 'node:test'
import assert from 'node:assert/strict'
import { findSettings } from './src/settingsIndex.ts'
import { settingsStatus, setupSteps } from './src/settingsStatus.ts'

const setup = {
  enabledMediaTypes: ['movies', 'tv'],
  hasTmdbApiKey: false,
  counts: {
    folders: 2,
    profiles: 3,
    formats: 6,
    lists: 1,
    indexers: 0,
    prowlarr: true,
    clients: 2,
    users: 4,
    admins: 1,
    targets: 2,
    failedHooks: 0,
    failedNotifications: 1,
  },
}
test('search finds nested controls across multiple keywords', () => {
  assert.equal(findSettings('TEST  qbittorrent')[0][0], 'Download clients')
  assert.equal(findSettings('subtitles')[0][0], 'Playback')
  assert.equal(findSettings('database backup')[0][3], '/backups')
  assert.equal(findSettings('Jellyfin')[0][3], '/mediaservers')
  assert.deepEqual(findSettings('unrecognized'), [])
})
test('unavailable status does not manufacture warnings or successful health checks', () => {
  assert.deepEqual(settingsStatus(undefined, undefined, 0, 'Alex'), { Account: { text: 'Alex' } })
})
test('warnings reflect setup, recent failures, and unreachable folders and clients', () => {
  const status = settingsStatus(
    setup,
    { level: 'error', rootFolders: [{ status: 'error' }] },
    1,
    'Alex'
  )
  assert.ok(status.Media.issue)
  assert.ok(status.System.issue)
  assert.ok(status['Download clients'].issue)
  assert.equal(status.Indexers.text, 'Prowlarr')
  assert.equal(status.Integrations.suffix, '/notifications')
  const music = settingsStatus({ ...setup, enabledMediaTypes: ['music'] }, undefined, 0, 'Alex')
  assert.ok(!music.Media.issue)
})
test('setup checklist tracks the same gaps Settings flags and ignores optional steps', () => {
  const fresh = {
    enabledMediaTypes: ['movies', 'music'],
    hasTmdbApiKey: false,
    counts: { ...setup.counts, folders: 0, profiles: 0, indexers: 0, prowlarr: false, clients: 0, users: 1 },
  }
  const pending = (data) =>
    setupSteps(data)
      .filter((step) => !step.done && !step.optional)
      .map((step) => step.key)
  assert.deepEqual(pending(fresh), ['folders', 'metadata', 'quality', 'indexers', 'clients'])
  const household = setupSteps(fresh).find((step) => step.key === 'household')
  assert.equal(household.optional, true)
  assert.equal(household.done, false)
  assert.deepEqual(pending({ ...fresh, enabledMediaTypes: ['music', 'books'] }), [
    'folders',
    'quality',
    'indexers',
    'clients',
  ])
  assert.deepEqual(pending(setup), ['metadata'])
  assert.deepEqual(pending({ ...setup, hasTmdbApiKey: true }), [])
  const status = settingsStatus(fresh, undefined, 0, 'Alex')
  for (const [step, page] of [
    ['folders', 'Media'],
    ['quality', 'Quality'],
    ['indexers', 'Indexers'],
    ['clients', 'Download clients'],
  ])
    assert.equal(status[page].issue, pending(fresh).includes(step), step)
  for (const step of setupSteps(fresh)) assert.match(step.href, /^#\/tools\/[a-z-]+$/)
})
