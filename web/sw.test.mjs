import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import vm from 'node:vm'

const source = await readFile(new URL('./public/sw.js', import.meta.url), 'utf8')

/** Runs the service worker against a browser that writes down what it is told. */
function worker(windows = []) {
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
  vm.runInNewContext(source, { self, URL })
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
  await send('push', message('{"body":"One of your requests is ready.","tag":"a","url":"/#/requests"}'))
  const [[title, options]] = seen.shown
  assert.equal(title, 'Hamster')
  assert.equal(options.body, 'One of your requests is ready.')
  assert.equal(options.tag, 'a')
  assert.equal(options.data.url, '/#/requests')
})
test('an unreadable message still shows a neutral text', async () => {
  const { seen, send } = worker()
  await send('push', message('{'))
  await send('push', { data: null })
  assert.equal(seen.shown.length, 2)
  assert.match(seen.shown[0][1].body, /news about one of your requests/)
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
test('a click never leaves Hamster', async () => {
  const { seen, send } = worker()
  await send('notificationclick', click('https://elsewhere.test/'))
  await send('notificationclick', { notification: { close() {}, data: null } })
  assert.deepEqual(seen.opened, Array(2).fill('https://hamster.test/#/requests'))
})
test('the worker leaves requests and caches alone', () => {
  const { handlers } = worker()
  assert.deepEqual(Object.keys(handlers).sort(), ['activate', 'install', 'notificationclick', 'push'])
})
