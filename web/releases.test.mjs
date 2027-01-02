import test from 'node:test'
import assert from 'node:assert/strict'
import {
  NO_FILTERS,
  activeFilters,
  ageInDays,
  filterReleases,
  formatAge,
  releaseTail,
  resolution,
  resolutions,
  sizeLimits,
  sortReleases,
  tradeOffs,
  whyItWins,
  withoutValue,
} from './src/releases.ts'

const GIB = 1024 ** 3
const row = (title, extra = {}) => ({
  title,
  token: title,
  indexer: 'News',
  protocol: 'usenet',
  size: 4 * GIB,
  grabs: null,
  seeders: null,
  published: null,
  ...extra,
})
const titles = (rows) => rows.map((r) => r.title).join('')

test('grabs sort as numbers both ways, with unknown values last and zero as a value', () => {
  const rows = [
    row('A', { grabs: 97 }),
    row('B'),
    row('C', { grabs: 1204 }),
    row('D', { grabs: 0 }),
    row('E', { grabs: 310 }),
  ]
  assert.equal(titles(sortReleases(rows, { key: 'grabs', dir: 'desc' })), 'CEADB')
  assert.equal(titles(sortReleases(rows, { key: 'grabs', dir: 'asc' })), 'DAECB')
  assert.equal(withoutValue(rows, 'grabs'), 1)
  assert.equal(withoutValue(rows, 'title'), 0)
  // The order of the server is the ranking, and sorting never changes the original list.
  assert.equal(titles(sortReleases(rows, { key: 'best', dir: 'desc' })), 'ABCDE')
  assert.equal(titles(rows), 'ABCDE')
})

test('sizes and ages that indexers leave out are unknown', () => {
  const now = Date.now()
  const ago = (days) => new Date(now - days * 86400000).toUTCString()
  const rows = [
    row('A', { size: 0, published: 'yesterday-ish' }),
    row('B', { size: 9 * GIB, published: ago(400) }),
    row('C', { size: GIB, published: ago(3) }),
  ]
  assert.equal(titles(sortReleases(rows, { key: 'size', dir: 'asc' })), 'CBA')
  assert.equal(titles(sortReleases(rows, { key: 'size', dir: 'desc' })), 'BCA')
  assert.equal(titles(sortReleases(rows, { key: 'age', dir: 'asc' })), 'CBA')
  assert.equal(ageInDays(rows[0]), null)
  assert.equal(formatAge(rows[0]), null)
  assert.equal(formatAge(rows[2]), '3d')
  assert.deepEqual(sizeLimits(rows), [1, 2, 5])
  assert.equal(titles(filterReleases(rows, { ...NO_FILTERS, maxSize: 5 })), 'C')
})

test('resolution comes from the parsed quality, then from the name', () => {
  assert.equal(resolution(row('Film.2022.UHD.BluRay')), '2160p')
  assert.equal(resolution(row('Film.720p.WEB')), '720p')
  assert.equal(resolution(row('Film.1080.Days')), null)
  assert.equal(resolution(row('x', { quality: { resolution: '1080p' } })), '1080p')
  assert.deepEqual(resolutions([row('a.720p'), row('b.2160p'), row('c'), row('d.1080p')]), [
    '2160p',
    '1080p',
    '720p',
  ])
})

test('filters combine and count', () => {
  const rows = [
    row('River.1080p.WEB', { accepted: true }),
    row('River.720p.WEB', { accepted: false }),
    row('River.1080p.HDTS', { accepted: false, protocol: 'torrent' }),
  ]
  const filters = { ...NO_FILTERS, text: ' river WEB ', matchesOnly: true }
  assert.equal(titles(filterReleases(rows, filters)), 'River.1080p.WEB')
  assert.equal(activeFilters(filters), 2)
  assert.equal(activeFilters({ ...NO_FILTERS, text: '  ' }), 0)
  assert.equal(filterReleases(rows, { ...NO_FILTERS, protocol: 'torrent' }).length, 1)
  // Direct results have no verdict, so they are never hidden as rejected.
  assert.equal(filterReleases([row('a')], { ...NO_FILTERS, matchesOnly: true }).length, 1)
})

test('best match reasons use only reported facts', () => {
  const proposal = {
    profile: 'HD-1080p',
    skippedIndexers: [],
    considered: 12,
    eligible: 3,
    release: row('A', {
      score: 1055,
      size: 9 * GIB,
      grabs: 97,
      customFormats: [
        { name: 'HEVC', score: 30 },
        { name: 'Dub', score: -5 },
      ],
    }),
    runnerUp: row('B', { score: 1024, grabs: 1204 }),
  }
  assert.deepEqual(whyItWins(proposal), [
    'Meets every rule of HD-1080p',
    'Scores 31 points more than the next best of 3',
    'Preferred format HEVC (+30)',
  ])
  assert.deepEqual(tradeOffs(proposal), [
    '5 GiB larger than the next best',
    '97 grabs. The next best has 1,204',
    'Less wanted format Dub (-5)',
  ])
  const alone = { ...proposal, runnerUp: null, eligible: 1 }
  assert.match(whyItWins(alone)[1], /only one of 12/)
  const tie = { ...proposal, runnerUp: row('B', { score: 1055 }) }
  assert.match(whyItWins(tie)[1], /Same score/)
  const torrent = row('T', { protocol: 'torrent', seeders: 1, size: null })
  assert.deepEqual(tradeOffs({ ...alone, release: torrent, skippedIndexers: ['Slow'] }), [
    'The indexer did not report its size',
    'Only 1 seeder, so it may be slow or never finish',
    'The indexer did not report grabs',
    'Slow did not answer, so a better release may exist',
  ])
})

test('the end of a release name is short, starts at a word and is marked as cut', () => {
  for (const [title, tail] of [
    ['The.Long.Show.S01E02.1080p.WEB-DL.H264-SINGLE', '…H264-SINGLE'],
    ['River.2024.1080p.WEB', '…1080p.WEB'],
    ['Nora Quill - Zinc Tower EPUB-QUIET', '…EPUB-QUIET'],
    ['River', 'River'],
    ['River 24', 'River 24'],
    ['', ''],
  ])
    assert.equal(releaseTail(title), tail)
  assert.equal(releaseTail('x'.repeat(80)), '…' + 'x'.repeat(23))
})
