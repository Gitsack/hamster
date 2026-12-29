import test from 'node:test'
import assert from 'node:assert/strict'
import {
  atPercent,
  headingAt,
  parsePlace,
  percentAt,
  placeText,
  resolveLink,
  safeStyle,
  savedText,
  textColumns,
} from './src/epub.ts'

test('a place is a chapter and a character', () => {
  assert.deepEqual(parsePlace('3:1204'), { chapter: 3, offset: 1204 })
  assert.equal(placeText({ chapter: 3, offset: 1204 }), '3:1204')
  for (const bad of ['', '3', '-1:2', '1:2:3', 'a:b', 7, null, undefined])
    assert.equal(parsePlace(bad), undefined)
})

test('progress weighs chapters by their length', () => {
  const chapters = [100, 300, 600].map((size) => ({ path: 'x', size }))
  assert.equal(percentAt(chapters, 0, 0), 0)
  assert.equal(percentAt(chapters, 1, 0.5), 25)
  assert.equal(percentAt(chapters, 2, 1), 100)
  assert.deepEqual(atPercent(chapters, 25), { chapter: 1, share: 0.5 })
  assert.deepEqual(atPercent(chapters, 40), { chapter: 2, share: 0 })
  assert.deepEqual(atPercent(chapters, 100), { chapter: 2, share: 1 })
  assert.equal(percentAt([], 0, 0), 0)
})

test('the current heading is the last one that has started', () => {
  const contents = [
    { title: 'One', chapter: 1, depth: 0 },
    { title: 'Evening', chapter: 1, anchor: 'evening', depth: 1 },
    { title: 'Three', chapter: 3, depth: 0 },
  ]
  const start = (anchor) => (anchor === 'evening' ? 500 : undefined)
  const at = (chapter, offset) => headingAt(contents, { chapter, offset }, start)
  assert.equal(at(0, 0), -1)
  assert.equal(at(1, 499), 0)
  assert.equal(at(1, 500), 1)
  // A chapter without an entry belongs to the one before it.
  assert.equal(at(2, 0), 1)
  assert.equal(at(3, 9), 2)
})

test('links stay inside the book', () => {
  const from = 'OEBPS/text/one harbour.xhtml'
  assert.deepEqual(resolveLink(from, 'notes.xhtml#n%201'), {
    path: 'OEBPS/text/notes.xhtml',
    anchor: 'n 1',
  })
  assert.equal(resolveLink(from, '#top').path, from)
  assert.equal(resolveLink(from, '../../../../a.png').path, 'a.png')
  for (const href of [
    'https://example.com/',
    '//example.com/a',
    'javascript:alert(1)',
    'data:text/html,x',
    'mailto:a@example.com',
    'http://[',
  ])
    assert.equal(resolveLink(from, href), undefined, href)
})

test('books style their text but nothing that loads, covers or recolours', () => {
  for (const [property, value] of [
    ['text-align', 'center'],
    ['font-style', 'italic'],
    ['font-size', '1.4em'],
    ['font-size', '120%'],
    ['margin-left', '2em'],
    ['text-indent', '0px'],
  ])
    assert.ok(safeStyle(property, value), property + ': ' + value)
  for (const [property, value] of [
    ['background-image', 'url(https://example.com)'],
    ['position', 'fixed'],
    ['color', 'white'],
    ['font-family', 'Remote'],
    ['font-size', '8px'],
    ['font-size', '40em'],
    ['font-size', '0.1em'],
    ['margin-left', '-4em'],
    ['margin-left', '900em'],
    ['text-align', 'url(x)'],
    ['list-style-type', 'url(x)'],
    ['constructor', 'x'],
  ])
    assert.ok(!safeStyle(property, value), property + ': ' + value)
})

test('typography has comfortable defaults and ignores broken choices', () => {
  const usual = savedText()
  assert.deepEqual(usual, {
    layout: 'pages',
    size: 18,
    spacing: 'normal',
    margins: 'normal',
    font: 'serif',
    paper: undefined,
  })
  for (const broken of ['{', 'null', '7', '{"size":900,"paper":"x","font":3,"layout":"strip"}'])
    assert.deepEqual(savedText(broken), usual)
  assert.equal(savedText('{"paper":"sepia","size":24}').paper, 'sepia')
  assert.equal(savedText('{"paper":"sepia","size":24}').size, 24)
})

test('columns fill the window exactly, so whole pages scroll', () => {
  const view = savedText()
  for (const width of [320, 390, 768, 1024, 1440, 2560])
    for (const size of [14, 18, 34])
      for (const layout of ['pages', 'scroll']) {
        const { count, width: text, gap } = textColumns(width, { ...view, size, layout })
        assert.ok(Math.abs((text + gap) * count - width) < 0.01)
        assert.ok(text >= 60 && text <= 36 * size)
        assert.ok(gap >= 28)
      }
  assert.equal(textColumns(390, view).count, 1)
  assert.equal(textColumns(1440, view).count, 2)
  assert.equal(textColumns(1440, { ...view, layout: 'scroll' }).count, 1)
})
