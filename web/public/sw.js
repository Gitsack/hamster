// Shows push messages and opens Hamster from them. It never handles requests.
self.addEventListener('install', () => self.skipWaiting())
self.addEventListener('activate', (event) => event.waitUntil(self.clients.claim()))

/** A message can arrive long after it was sent. push.ts notes whose browser this is by then. */
async function belongsTo(user) {
  try {
    const owner = await caches.match('/owner', { cacheName: 'hamster-push' })
    return !!user && !!owner && (await owner.text()) === user
  } catch {
    return false
  }
}

async function show(message) {
  const { tag, user } = message
  const display = (body, url) =>
    self.registration.showNotification('Hamster', {
      body,
      tag,
      icon: '/icon-192.png',
      badge: '/badge-96.png',
      data: { url },
    })
  const neutral = () => display('There is news in Hamster.', '/')
  if (!(await belongsTo(user))) return neutral()
  // The page opens the link only for this account.
  await display(message.body || 'There is news about one of your requests.', `${message.url}?for=${user}`)
  // The account may have changed in between. The same tag replaces what is on the screen.
  if (!(await belongsTo(user))) return neutral()
}

self.addEventListener('push', (event) => {
  let message = {}
  try {
    message = event.data.json()
  } catch {
    // Browsers require a notification for every message, even one that cannot be read.
  }
  event.waitUntil(show(message))
})

self.addEventListener('notificationclick', (event) => {
  event.notification.close()
  let target = new URL('/#/requests', self.location.origin)
  try {
    const url = new URL(event.notification.data.url, self.location.origin)
    if (url.origin === self.location.origin) target = url
  } catch {
    // Keep the list of requests.
  }
  event.waitUntil(
    (async () => {
      // The account may have changed since the message was shown.
      const user = new URLSearchParams(target.hash.split('?')[1]).get('for')
      if (user && !(await belongsTo(user))) target = new URL('/', self.location.origin)
      const windows = await self.clients.matchAll({ type: 'window' })
      const open = windows.find((client) => new URL(client.url).pathname === '/')
      if (!open) return self.clients.openWindow(target.href)
      await open.focus()
      return open.navigate(target.href)
    })()
  )
})
