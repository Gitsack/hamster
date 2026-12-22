import test from 'node:test'
import assert from 'node:assert/strict'
import { findSettings } from './src/settingsIndex.ts'
import { settingsStatus } from './src/settingsStatus.ts'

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
