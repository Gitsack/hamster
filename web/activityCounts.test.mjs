import test from 'node:test'
import assert from 'node:assert/strict'
import { downloadProblems, tally } from './src/activityCounts.ts'

const none = {
  active: 0,
  failed: 0,
  stalled: 0,
  failedRoutine: 0,
  archived: 0,
  importing: 0,
  stuckImporting: 0,
  unmatchedPending: 0,
  unreachable: [],
}

test('stalled transfers and stuck imports count as problems, not as moving', () => {
  const counts = { ...none, active: 4, stalled: 1, importing: 2, stuckImporting: 1, failed: 3 }
  assert.deepEqual(tally(counts), { transfers: 3, imports: 1, moving: 4, problems: 5 })
})

test('routine failures, archived ones and unmatched files are neither', () => {
  const counts = { ...none, failedRoutine: 9, archived: 4, unmatchedPending: 5 }
  assert.deepEqual(tally(counts), { transfers: 0, imports: 0, moving: 0, problems: 0 })
  assert.equal(tally(undefined).problems, 0)
})

test('the listed problems add up to the total and each has its own view', () => {
  const counts = {
    ...none,
    active: 2,
    stalled: 2,
    importing: 1,
    stuckImporting: 1,
    failed: 3,
    unreachable: [{ name: 'Backup client', type: 'sabnzbd' }],
  }
  const rows = downloadProblems(counts)
  assert.equal(
    rows.reduce((sum, row) => sum + row.count, 0),
    tally(counts).problems
  )
  assert.equal(tally(counts).moving, 0)
  assert.equal(new Set(rows.map((row) => row.href)).size, rows.length)
  assert.equal(rows.at(-1).detail, 'Backup client')
})
