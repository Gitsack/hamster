import test from 'node:test'
import assert from 'node:assert/strict'
import { canRequest, openRequest, statusLabel } from './src/requestState.ts'

const entry = (status, request = null, more = {}) => ({
  status,
  request,
  libraryId: 'lib',
  downloadId: null,
  files: 0,
  total: 1,
  ...more,
})

test('members can only ask for what is not here and not asked for', () => {
  for (const section of ['movies', 'tvshows', 'albums', 'books']) {
    assert.equal(canRequest(section, undefined), true)
    assert.equal(canRequest(section, entry('missing')), true)
    for (const status of ['available', 'requested', 'downloading'])
      assert.equal(canRequest(section, entry(status)), false, status)
    for (const asked of ['pending', 'approved', 'declined'])
      assert.equal(canRequest(section, entry('missing', asked)), false, asked)
  }
  assert.equal(canRequest('tvshows', entry('partial')), true)
  assert.equal(canRequest('tvshows', entry('partial', 'pending')), false)
  assert.equal(canRequest('albums', entry('partial')), false)
  for (const section of ['artists', 'authors']) assert.equal(canRequest(section, undefined), false)
})

test('a request shows its own state without hiding files or transfers', () => {
  assert.equal(statusLabel(undefined), undefined)
  assert.equal(statusLabel(entry('requested')), 'Requested')
  assert.equal(statusLabel(entry('requested', 'pending')), 'Awaiting approval')
  assert.equal(statusLabel(entry('requested', 'approved')), 'Approved')
  assert.equal(statusLabel(entry('missing', 'declined')), 'Declined')
  assert.equal(statusLabel(entry('available', 'approved')), 'In library')
  assert.equal(statusLabel(entry('downloading', 'pending')), 'Downloading')
  assert.equal(statusLabel(entry('partial', 'pending')), 'Partially available')
  assert.equal(openRequest(entry('partial', 'pending')), 'pending')
  assert.equal(openRequest(entry('requested', 'pending')), undefined)
})
