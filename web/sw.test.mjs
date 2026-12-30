import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import vm from 'node:vm'

const source = await readFile(new URL('./public/sw.js', import.meta.url), 'utf8')

/** Runs the service worker against a browser that writes down what it is told. Each look at
 * the owner takes the next entry of `owners`, and the last one stays. */
function worker(windows = [], owners = ['sam']) {
  const handlers = {}
  const seen = { shown: [], opened: [], actions: [] }
  const self = {
    location: { origin: 'https://hamster.test' },
    addEventListener: (type, handler) => (handlers[type] = handler),
    registration: { showNotification: async (...args) => seen.shown.push(args) },
    clients: {
      matchAll: async () =>
        windows.map((url) => ({
          url,
          focus: async () => seen.actions.push('focus'),
          navigate: async (to) => seen.actions.push(to),
        })),
      openWindow: async (url) => seen.opened.push(url),
    },
  }
  const caches = {
    match: async (path, { cacheName }) => {
      assert.deepEqual([path, cacheName], ['/owner', 'hamster-push'])
      const owner = owners.length > 1 ? owners.shift() : owners[0]
      if (owner instanceof Error) throw owner
      return owner && { text: async () => owner }
    },
  }
  vm.runInNewContext(source, { self, URL, URLSearchParams, caches })
  const send = async (type, event) => {
    let done
    handlers[type]({ ...event, waitUntil: (work) => (done = work) })
    await done
  }
  return { seen, send, handlers }
}
const message = (value) => ({ data: { json: () => JSON.parse(value) } })
const click = (url) => ({ notification: { close() {}, data: { url } } })

test('a message shows what the server wrote and nothing else', async () => {
  const { seen, send } = worker()
  await send('push', message('{"body":"One of your requests is ready.","tag":"a","url":"/#/requests","user":"sam"}'))
  const [[title, options]] = seen.shown
  assert.equal(title, 'Hamster')
  assert.equal(options.body, 'One of your requests is ready.')
  assert.equal(options.tag, 'a')
  assert.equal(options.data.url, '/#/requests?for=sam', 'The page checks who it is for')
})
test('an unreadable message still shows a neutral text', async () => {
  const { seen, send } = worker()
  await send('push', message('{'))
  await send('push', { data: null })
  assert.equal(seen.shown.length, 2)
  assert.equal(seen.shown[0][1].body, 'There is news in Hamster.')
})
test('a message for anyone but the owner of this browser says nothing', async () => {
  const late = message('{"body":"River is ready to watch.","tag":"a","url":"/#/movies/1","user":"sam"}')
  const unnamed = message('{"body":"River is ready to watch.","tag":"a","url":"/#/movies/1"}')
  for (const [owner, sent] of [['kim', late], [undefined, late], [new Error('No storage'), late], ['sam', unnamed]]) {
    const { seen, send } = worker([], [owner])
    await send('push', sent)
    assert.equal(seen.shown.length, 1, 'Browsers require a notification')
    const [, options] = seen.shown[0]
    assert.equal(options.body, 'There is news in Hamster.')
    assert.equal(options.data.url, '/')
  }
})
test('a title is replaced when the account changes while it is shown', async () => {
  const { seen, send } = worker([], ['sam', 'kim'])
  await send('push', message('{"body":"River is ready.","tag":"a","url":"/#/movies/1","user":"sam"}'))
  assert.deepEqual(seen.shown.map(([, o]) => [o.body, o.tag, o.data.url]), [
    ['River is ready.', 'a', '/#/movies/1?for=sam'],
    ['There is news in Hamster.', 'a', '/'],
  ])
})
test('a click opens the title, in the window that is there if any', async () => {
  const closed = worker()
  await closed.send('notificationclick', click('/#/movies/1'))
  assert.deepEqual(closed.seen.opened, ['https://hamster.test/#/movies/1'])
  const open = worker(['https://hamster.test/#/tools/overview'])
  await open.send('notificationclick', click('/#/movies/1'))
  assert.deepEqual(open.seen.opened, [])
  assert.deepEqual(open.seen.actions, ['focus', 'https://hamster.test/#/movies/1'])
})
test('a click opens the title only while the browser is noted for that account', async () => {
  for (const [owner, opened] of [['sam', '/#/movies/1?for=sam'], ['kim', '/'], [undefined, '/'], [new Error('No storage'), '/']]) {
    const { seen, send } = worker([], [owner])
    await send('notificationclick', click('/#/movies/1?for=sam'))
    assert.deepEqual(seen.opened, ['https://hamster.test' + opened])
  }
})
test('a click never leaves Hamster', async () => {
  const { seen, send } = worker()
  await send('notificationclick', click('https://elsewhere.test/'))
  await send('notificationclick', { notification: { close() {}, data: null } })
  assert.deepEqual(seen.opened, Array(2).fill('https://hamster.test/#/requests'))
})
test('the worker leaves requests alone', () => {
  const { handlers } = worker()
  assert.deepEqual(Object.keys(handlers).sort(), ['activate', 'install', 'notificationclick', 'push'])
})
