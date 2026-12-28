import test from 'node:test'
import assert from 'node:assert/strict'
import { grouped, outcome } from './src/wanted.ts'

const row = (groupId, season, itemId, section = 'tvshows') => ({ groupId, season, itemId, section })

test('folds episodes by show and season without merging neighbours', () => {
  const groups = grouped([
    row('a', 1, '1'),
    row('a', 1, '2'),
    row('a', 2, '3'),
    row('b', 2, '4'),
    row('b', null, '5', 'albums'),
    row('b', null, '6', 'albums'),
  ])
  assert.deepEqual(
    groups.map((g) => g.seasons.map((s) => s.rows.map((r) => r.itemId))),
    [[['1', '2'], ['3']], [['4']], [['5', '6']]]
  )
  assert.equal(new Set(groups.map((g) => g.key)).size, 3)
})

test('explains the last search', () => {
  const skipped = (skipped, message) => outcome({ phase: 'skipped', skipped, message })
  assert.equal(skipped({}, 'No eligible match.'), 'No releases found')
  assert.equal(
    skipped({ 'Identity needs review': 1, 'Profile or title mismatch': 4 }),
    '5 releases rejected: Profile or title mismatch'
  )
  assert.equal(skipped({ 'No improvement over existing file': 3 }), 'Nothing better than your file')
  assert.equal(
    skipped({ 'No improvement over existing file': 3, 'Failed recently': 1 }),
    '4 releases rejected: Failed recently'
  )
  assert.equal(skipped(null, 'No indexer answered.'), 'No indexer answered.')
  assert.equal(outcome({ phase: 'suggested', release: 'A.B' }), 'Match found: A.B')
  // Hamster 1.x stored a time without a result.
  assert.equal(outcome({}), '')
})
