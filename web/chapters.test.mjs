import test from 'node:test'
import assert from 'node:assert/strict'
import { chapterAt, chapterEnded, nextChapter, previousChapter } from './src/chapters.ts'

const chapters = [
  { title: 'One', start: 2, end: 60 },
  { title: 'Two', start: 60, end: 90 },
  { title: 'Three', start: 90, end: 120 },
]

test('finds the chapter at a position', () => {
  assert.equal(chapterAt(chapters, 0), -1)
  assert.equal(chapterAt(chapters, 59), 0)
  // Seeking to 60 may report 59.99.
  assert.equal(chapterAt(chapters, 59.99), 1)
  assert.equal(chapterAt(chapters, 500), 2)
  assert.equal(chapterAt([], 5), -1)
})

test('previous restarts a chapter first, then goes back', () => {
  assert.equal(previousChapter(chapters, 70), 60)
  assert.equal(previousChapter(chapters, 62), 2)
  assert.equal(previousChapter(chapters, 3), 0)
  assert.equal(previousChapter(chapters, 0), 0)
})

test('next stops at the last chapter', () => {
  assert.equal(nextChapter(chapters, 0), 2)
  assert.equal(nextChapter(chapters, 60), 90)
  assert.equal(nextChapter(chapters, 100), undefined)
})

test('only playback ends a chapter', () => {
  assert.equal(chapterEnded(chapters, 59.6, 59.9), true)
  assert.equal(chapterEnded(chapters, 50, 50.3), false)
  assert.equal(chapterEnded(chapters, 10, 70), false)
  assert.equal(chapterEnded(chapters, 61, 58), false)
})
