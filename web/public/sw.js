// Shows push messages and opens Hamster from them. It never touches requests or caches.
self.addEventListener('install', () => self.skipWaiting())
self.addEventListener('activate', (event) => event.waitUntil(self.clients.claim()))

self.addEventListener('push', (event) => {
  let message = {}
  try {
    message = event.data.json()
  } catch {
    // Browsers require a notification for every message, even one that cannot be read.
  }
  event.waitUntil(
    self.registration.showNotification('Hamster', {
      body: message.body || 'There is news about one of your requests.',
      tag: message.tag,
      icon: '/icon-192.png',
      badge: '/badge-96.png',
      data: { url: message.url },
    })
  )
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
      const windows = await self.clients.matchAll({ type: 'window' })
      const open = windows.find((client) => new URL(client.url).pathname === '/')
      if (!open) return self.clients.openWindow(target.href)
      await open.focus()
      return open.navigate(target.href)
    })()
  )
})
