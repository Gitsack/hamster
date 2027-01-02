import assert from 'node:assert/strict'
import test from 'node:test'
import { addStep, scanSteps, withoutFile } from './src/folderScan.ts'

const names = Array.from({ length: 25 }, (_, i) => String(i).padStart(2, '0'))
const step = (after) => {
  const start = after ? names.indexOf(after) + 1 : 0
  const part = names.slice(start, start + 10)
  return {
    files: part.map((path) => ({ path, matches: [] })),
    registered: 1,
    skipped: 0,
    next: start + 10 < names.length ? part.at(-1) : null,
  }
}
const paths = (report) => report.files.map((file) => file.path)

test('steps run one at a time to the end of the folder', async () => {
  let open = 0
  const shown = []
  await scanSteps(
    undefined,
    async (after) => {
      assert.equal(++open, 1)
      await new Promise((resolve) => setTimeout(resolve, 1))
      open--
      return step(after)
    },
    (report) => shown.push(report) > 0
  )
  assert.deepEqual(
    shown.map((report) => report.files.length),
    [10, 20, 25]
  )
  assert.deepEqual(paths(shown.at(-1)), names)
  assert.equal(shown.at(-1).registered, 3)
})

test('a stopped or failed scan resumes without gaps or repeats', async () => {
  let report
  const keep = (go) => (next) => ((report = next), go)
  await scanSteps(undefined, async (after) => step(after), keep(false))
  assert.equal(report.files.length, 10)
  await assert.rejects(
    scanSteps(report, async () => Promise.reject(new Error('offline')), keep(true)),
    /offline/
  )
  assert.equal(report.files.length, 10)
  await scanSteps(report, async (after) => step(after), keep(true))
  assert.deepEqual(paths(report), names)
})

test('a scan that stands still or goes in circles ends with an error', async () => {
  const first = step()
  for (const positions of [['09'], ['14', '09'], ['14', '19', '14']]) {
    let calls = 0
    await assert.rejects(
      scanSteps(
        first,
        async () => ({ ...step(), files: [], next: positions[calls++] }),
        () => true
      ),
      /did not get any further/
    )
    assert.equal(calls, positions.length)
  }
})

test('repeated files are listed once and linked files move to registered', () => {
  const report = addStep(step(), { ...step(), next: '14' })
  assert.deepEqual(paths(report), names.slice(0, 10))
  const scan = withoutFile({ selected: 'a', kind: 'movie', page: 3, report }, '04')
  assert.equal(scan.report.files.length, 9)
  assert.equal(scan.report.registered, 3)
  assert.equal(scan.page, 3)
  assert.equal(withoutFile(scan, '04'), scan)
})
