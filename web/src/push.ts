import type { Api } from './api'

/** Why this browser cannot get push messages, or what the person chose. */
export type PushState = 'insecure' | 'home-screen' | 'unsupported' | 'blocked' | 'off' | 'on'

type Browser = {
  isSecureContext: boolean
  serviceWorker: boolean
  pushManager: boolean
  notification?: NotificationPermission
  ios: boolean
  standalone: boolean
}

export function browserNow(): Browser {
  return {
    isSecureContext: window.isSecureContext,
    serviceWorker: 'serviceWorker' in navigator,
    pushManager: 'PushManager' in window,
    notification: 'Notification' in window ? Notification.permission : undefined,
    // iPads call themselves Macs, but Macs have no touch screen.
    ios:
      /iPhone|iPad|iPod/.test(navigator.userAgent) ||
      (/Mac/.test(navigator.userAgent) && navigator.maxTouchPoints > 1),
    standalone: matchMedia('(display-mode: standalone)').matches,
  }
}

/** What stands in the way, before asking the browser for its subscription. */
export function obstacle(browser: Browser): Exclude<PushState, 'off' | 'on'> | undefined {
  if (!browser.isSecureContext) return 'insecure'
  if (!browser.serviceWorker || !browser.pushManager || !browser.notification)
    return browser.ios && !browser.standalone ? 'home-screen' : 'unsupported'
  if (browser.notification === 'denied') return 'blocked'
}

export function keyBytes(key: string) {
  const text = atob(key.replaceAll('-', '+').replaceAll('_', '/'))
  return Uint8Array.from(text, (c) => c.charCodeAt(0))
}

async function current() {
  if (!('serviceWorker' in navigator) || !('PushManager' in window)) return null
  const worker = await navigator.serviceWorker.getRegistration('/')
  return (await worker?.pushManager.getSubscription()) ?? null
}

/**
 * Stops messages and takes away what an account left on the lock screen. With `only`, leaves
 * a newer subscription alone: another tab may have made it for the next account meanwhile.
 */
async function forget(only?: string) {
  const worker = await navigator.serviceWorker.getRegistration('/')
  const subscription = await worker?.pushManager.getSubscription()
  if (only && subscription && subscription.endpoint !== only) return
  for (const shown of (await worker?.getNotifications()) ?? []) shown.close()
  await subscription?.unsubscribe()
}

/**
 * All tabs share one subscription. Between looking at it and changing it, no other tab may.
 * Keep slow requests out, or one account waits for what another one left behind.
 */
const alone = async <T>(change: () => Promise<T>): Promise<T> =>
  await navigator.locks.request('hamster-push', change)

/**
 * Notes for sw.js whose messages may be shown here. Needs no server, so nothing arrives for an
 * earlier account while its subscription still exists. With `leaving`, only ends that account:
 * another tab may have signed in the next one. A session that expires changes nothing.
 */
export async function setOwner(next?: string, leaving?: string) {
  if (!('caches' in window) || !('serviceWorker' in navigator)) return
  await navigator.locks.request('hamster-push-owner', async () => {
    const store = await caches.open('hamster-push')
    const before = await (await store.match('/owner'))?.text()
    if (before === next || (leaving && before !== leaving)) return
    // First remove it: if storing fails, messages stay neutral.
    await store.delete('/owner')
    if (next) await store.put('/owner', new Response(next))
    const worker = await navigator.serviceWorker.getRegistration('/')
    for (const shown of (await worker?.getNotifications()) ?? []) shown.close()
  })
}

// What the server said belongs to a session. In a tab that was left behind, the browser's
// subscription may be the one of the next account.
const own = new WeakMap<Api, string>()

// Signing in, turning on and signing out follow each other. Each session has its own queue.
const queues = new WeakMap<Api, Promise<unknown>>()
function inOrder<T>(request: Api, run: () => Promise<T>): Promise<T> {
  const result = (queues.get(request) ?? Promise.resolve()).then(run)
  queues.set(
    request,
    result.catch(() => {})
  )
  return result
}

/**
 * Whether this browser sends push messages to the account that is open. When it was
 * someone else's, their messages end here.
 */
export function checkPush(request: Api) {
  return inOrder(request, async () => {
    const subscription = await current()
    if (!subscription) return { active: false, showTitles: false }
    const state = await request<{ active: boolean; showTitles: boolean }>('me/push/check', {
      endpoint: subscription.endpoint,
    })
    if (state.active) own.set(request, subscription.endpoint)
    else await alone(() => forget(subscription.endpoint))
    return state
  })
}

const register = (request: Api, subscription: PushSubscription, showTitles: boolean) => {
  const { p256dh, auth } = subscription.toJSON().keys ?? {}
  const body = { endpoint: subscription.endpoint, p256dh, auth, showTitles }
  return request<void>('me/push', body, undefined, 'PUT')
}

/** Call from a click: browsers only ask for permission after one. */
export async function turnOnPush(request: Api, key: string) {
  if ((await Notification.requestPermission()) !== 'granted') return false
  return inOrder(request, async () => {
    const subscription = await alone(async () => {
      // The question may have been open for long. Fails when someone else is signed in now,
      // and before anything of theirs is touched.
      await request('me/push', undefined, AbortSignal.timeout(10000))
      // Starts over, so a subscription of an earlier account or server key is never reused.
      await forget()
      await navigator.serviceWorker.register('/sw.js')
      const worker = await navigator.serviceWorker.ready
      return worker.pushManager.subscribe({
        userVisibleOnly: true,
        applicationServerKey: keyBytes(key),
      })
    })
    try {
      await register(request, subscription, false)
    } catch (error) {
      await alone(() => forget(subscription.endpoint))
      throw error
    }
    own.set(request, subscription.endpoint)
    return true
  })
}

export function showPushTitles(request: Api, showTitles: boolean) {
  return inOrder(request, async () => {
    const subscription = await current()
    if (!subscription) throw new Error('This browser is no longer subscribed. Turn it on again.')
    await register(request, subscription, showTitles)
  })
}

export async function testPush(request: Api) {
  const subscription = await current()
  if (!subscription) throw new Error('This browser is no longer subscribed. Turn it on again.')
  await request('me/push/test', { endpoint: subscription.endpoint })
}

/** Also part of signing out. Ends locally even when the server cannot be reached. */
export function turnOffPush(request: Api) {
  return inOrder(request, async () => {
    const subscription = await current()
    if (!subscription) return
    try {
      await request('me/push', { endpoint: subscription.endpoint }, undefined, 'DELETE')
    } catch {
      // The push service tells the server on the next message that this address is gone.
      if (own.get(request) !== subscription.endpoint) return
    }
    await alone(() => forget(subscription.endpoint))
  })
}
