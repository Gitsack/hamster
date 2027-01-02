import assert from 'node:assert/strict'
import test from 'node:test'
import { releaseQuery } from './src/kinds.ts'

test('only movies are searched with their year', () => {
  assert.equal(releaseQuery({ title: 'Silver River', year: 2022 }, 'movies'), 'Silver River 2022')
  assert.equal(releaseQuery({ title: 'Harbor Lights', year: 2026 }, 'tvshows'), 'Harbor Lights')
  const creator = { title: 'Nora Quill' }
  assert.equal(releaseQuery({ title: 'Ivory Dock', year: 2023, creator }, 'books'), 'Nora Quill Ivory Dock')
  assert.equal(releaseQuery({ title: 'Elm Station', year: 2024, creator }, 'albums'), 'Nora Quill Elm Station')
})
