import test from 'node:test'
import assert from 'node:assert/strict'
import { inBatches, toggleRange } from './src/selection.ts'

const order = ['a', 'b', 'c', 'd', 'e']
const pick = (selected, id, anchor) => [...toggleRange(new Set(selected), order, id, anchor)].sort()

test('a click toggles one item and shift extends from the last one in either direction', () => {
  assert.deepEqual(pick([], 'b'), ['b'])
  assert.deepEqual(pick(['b'], 'b'), [])
  assert.deepEqual(pick(['b'], 'd', 'b'), ['b', 'c', 'd'])
  assert.deepEqual(pick(['d'], 'b', 'd'), ['b', 'c', 'd'])
  assert.deepEqual(pick(['a', 'b', 'c', 'd'], 'c', 'b'), ['a', 'd'])
})
test('a range falls back to one item when a filter hid its start', () => {
  assert.deepEqual(pick(['z'], 'd', 'z'), ['d', 'z'])
})
test('large selections are split to fit the server limit', () => {
  const ids = Array.from({ length: 1201 }, (_, i) => String(i))
  assert.deepEqual(
    inBatches(ids).map((batch) => batch.length),
    [500, 500, 201]
  )
  assert.deepEqual(inBatches(ids).flat(), ids)
  assert.deepEqual(inBatches([]), [])
})
