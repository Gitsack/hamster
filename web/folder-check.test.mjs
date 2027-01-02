import assert from 'node:assert/strict'
import test from 'node:test'
import { applyChange, doubtful, episodeCode, nearby, openReview, sorted, tick } from './src/folderCheck.ts'

const title = (id, section, state, name = id) => ({
  id, section, state, name, year: 2001, reason: null, error: null, options: [], choice: null, libraryId: null, guide: [],
})
const file = (id, titleId, state, more = {}) => ({
  id, titleId, state, path: id + '.mkv', size: 1, season: null, episodes: [], reason: null, target: id,
  selectable: state === 'ready', selected: state === 'ready', ...more,
})
const totals = { selected: 0 }

test('questions, ready files and left out files are kept apart', () => {
  const review = openReview({
    id: 'c',
    titles: [title('m', 'movies', 'clear'), title('q', 'movies', 'choice'), title('s', 'tvshows', 'clear')],
    files: [
      file('a', 'm', 'ready'),
      file('b', 'q', 'choice'),
      file('e2', 's', 'choice', { season: 1, episodes: [2], target: 's/1/2', reason: 'duplicate' }),
      file('e2x', 's', 'choice', { season: 1, episodes: [2], target: 's/1/2', reason: 'duplicate' }),
      file('e1', 's', 'ready', { season: 1, episodes: [1] }),
      file('x', null, 'out'),
    ],
    totals,
    revision: '1',
  })
  const ids = (list) => list.map((q) => q.files.map((f) => f.id).join('+'))
  const found = sorted(review)
  assert.deepEqual([ids(found.titles), ids(found.files)], [['b'], ['e2+e2x']])
  assert.deepEqual([ids(found.movies), ids(found.shows), found.out.length], [['a'], ['e1'], 1])

  // An answered question stays where it was answered, and is not listed twice.
  const next = applyChange(review, {
    titles: [title('q', 'movies', 'chosen')],
    files: [file('b', 'q', 'ready')],
    totals,
    revision: '2',
  })
  assert.equal(next.revision, '2')
  assert.deepEqual([ids(sorted(next).titles), ids(sorted(next).movies)], [['b'], ['a']])
  // After opening the page again it is an ordinary match.
  assert.deepEqual(ids(sorted(openReview({ ...next })).movies), ['a', 'b'])
  assert.deepEqual(tick(next, ['a', 'x'], false).files.filter((f) => f.selected).map((f) => f.id), ['b', 'e1'])
})

test('episode numbers', () => {
  const code = (season, ...episodes) => episodeCode({ season, episodes })
  assert.deepEqual([code(1, 2), code(0, 1), code(2, 1, 2), code(2, 1, 2, 3), code(2, 1, 4), code(1), code(null, 3)],
    ['S01E02', 'S00E01', 'S02E01–E02', 'S02E01–E03', 'S02E01+E04', '', ''])
})

test('films that may be listed under another title', () => {
  const film = (id, more) => ({ ...title(id, 'movies', 'clear'), choice: { title: id, year: 2001 }, ...more })
  const maybe = (id, owner, more) => file(id, owner, 'choice', { reason: 'maybe_listed', selectable: true, ...more })
  const listed = [[2000, true], [2003, true], [null, false], [2002, true]].map(([year, requested], i) => ({
    id: 'l' + i, title: 'L' + i, year, requested, downloading: false, elsewhere: null,
  }))
  const review = openReview({
    id: 'c',
    titles: [film('open', { near: 3, lookAgain: true }), film('none', { near: 3 }), film('said', { choice: { title: 'said', sameAs: 'l0' } })],
    files: [maybe('a', 'open'), maybe('b', 'none'), file('c', 'said', 'choice', { reason: 'duplicate', selectable: true })],
    totals,
    listed,
    revision: '1',
  })
  assert.deepEqual(nearby(review.titles[0], listed).map((row) => row.id), ['l0', 'l2', 'l3'])
  assert.deepEqual(nearby(review.titles[2], listed), [])
  assert.deepEqual([sorted(review).maybe.length, sorted(review).files.length], [3, 0])
  const found = doubtful(review)
  assert.deepEqual([found.near, found.all, found.again], [2, 2, 1])
  assert.deepEqual(found.wanted.map((row) => row.id), ['l0', 'l3'])
  assert.equal(doubtful(tick(review, ['a'], true)).near, 1)
})

test('a movie that has its file is no reason to warn, and saying so leaves the new file out', () => {
  const entry = { id: 'l', title: 'L', year: 2001, requested: true, downloading: false, elsewhere: null, hasFile: true }
  const film = { ...title('a', 'movies', 'clear'), choice: { title: 'A', year: 2001 }, near: 1, lookAgain: true }
  const open = openReview({
    id: 'c', titles: [film], totals, listed: [entry], revision: '1',
    files: [file('1', 'a', 'choice', { reason: 'maybe_listed', selectable: true })],
  })
  assert.deepEqual([doubtful(open).near, doubtful(open).wanted], [1, []])
  const said = {
    titles: [{ ...film, near: 0, choice: { ...film.choice, sameAs: 'l' } }],
    files: [file('1', 'a', 'out', { reason: 'has_file' })], totals, revision: '2',
  }
  // It stays where it was answered. Opened again, it is among the files left out.
  const next = applyChange(open, said)
  assert.deepEqual([sorted(next).maybe.length, sorted(next).out.length], [1, 0])
  const later = openReview({ ...open, ...said })
  assert.deepEqual([sorted(later).maybe.length, sorted(later).out.length], [0, 1])
})

test('a request for a film with the same title and year can still download', () => {
  const film = (id, more) => ({ ...title(id, 'movies', 'clear'), choice: { title: id, year: 2001 }, libraryId: 'l' + id, ...more })
  const entry = (id, requested) => ({ id: 'l' + id, title: id, year: 2001, requested, downloading: false, elsewhere: null })
  const doubt = (id) => file(id, id, 'choice', { reason: 'imdb_entry', selectable: true })
  const review = openReview({
    id: 'c',
    titles: [film('a', { lookAgain: true }), film('b'), film('c', { lookAgain: true }), film('d')],
    files: ['a', 'b', 'c', 'd'].map(doubt),
    totals,
    listed: [entry('a', true), entry('b', true), entry('c', false), entry('d', false)],
    revision: '1',
  })
  const found = doubtful(review)
  assert.deepEqual(found.wanted.map((row) => row.id), ['la', 'lb'])
  assert.deepEqual([found.near, found.named, found.all, found.again], [0, 2, 3, 2])
  // Once it is answered, the file fulfills the request.
  assert.deepEqual(doubtful(tick(review, ['a', 'b'], true)).wanted, [])
})

test('an answer that TMDB contradicts comes first and stands for its group', () => {
  const film = (id, more) => ({ ...title(id, 'movies', 'clear'), choice: { title: 'B', year: 2001 }, ...more })
  const two = (id, owner, reason, target) => file(id, owner, 'choice', { reason, target, selectable: true })
  const review = openReview({
    id: 'c',
    titles: [film('a', { choice: { title: 'A' } }), film('b'), film('said', { conflict: 'Tin Harbor' })],
    files: [two('1', 'a', 'upgrades', 'x'), two('2', 'b', 'duplicate', 'y'), two('3', 'said', 'conflict_duplicate', 'y')],
    totals,
    revision: '1',
  })
  const { files } = sorted(review)
  assert.deepEqual(files.map((q) => [q.title.id, q.files.length]), [['said', 2], ['a', 1]])
})
