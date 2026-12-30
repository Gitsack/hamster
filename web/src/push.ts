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

/** The browser offers push, but its own service for it is switched off or does not answer. */
export class NoPushService extends Error {
  constructor(cause: unknown) {
    super('This browser can’t reach its push service. It may be switched off or offline.', {
      cause,
    })
  }
}
const fromBrowser = <T>(answer: Promise<T>) =>
  answer.catch((error) => {
    throw new NoPushService(error)
  })

async function current() {
  if (!('serviceWorker' in navigator) || !('PushManager' in window)) return null
  const worker = await navigator.serviceWorker.getRegistration('/')
  return worker ? await fromBrowser(worker.pushManager.getSubscription()) : null
}

/**
 * Stops messages and takes away what an account left on the lock screen. With `only`, leaves
 * a newer subscription alone: another tab may have made it for the next account meanwhile.
 */
async function forget(only?: string) {
  const worker = await navigator.serviceWorker.getRegistration('/')
  const subscription = worker && (await fromBrowser(worker.pushManager.getSubscription()))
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

const ownership = 'hamster-push-owner'

/**
 * sw.js shows titles only to the account noted as `/owner`. The note needs no server, so nothing
 * arrives for an earlier account while its subscription still exists. `/held` is the account
 * that lost the note because its session was refused. A session that expires changes nothing.
 */
async function withNote<T>(
  change: (read: (name: string) => Promise<string | undefined>, store: Cache) => Promise<T>
): Promise<T | undefined> {
  if (!('caches' in window) || !('serviceWorker' in navigator)) return
  return await navigator.locks.request(ownership, async () => {
    const store = await caches.open('hamster-push')
    return change(async (name) => (await store.match(name))?.text(), store)
  })
}

async function closeShown() {
  const worker = await navigator.serviceWorker.getRegistration('/')
  for (const shown of (await worker?.getNotifications()) ?? []) shown.close()
}

/** Signing out. With `leaving`, leaves the next account alone: another tab may have signed it in. */
export async function dropOwner(leaving?: string) {
  await withNote(async (read, store) => {
    if (leaving && (await read('/held')) === leaving) await store.delete('/held')
    const owner = await read('/owner')
    if (!owner || (leaving && owner !== leaving)) return
    await store.delete('/owner')
    await closeShown()
  })
}

/**
 * The server says that someone else may be signed in by now. Takes titles off the screen and
 * keeps new messages neutral until a page knows who it is, however long that takes.
 */
export async function holdOwner(account?: string) {
  const held = await withNote(async (read, store) => {
    if (!account || (await read('/owner')) !== account) return false
    // First remove it: if anything after this fails, messages stay neutral.
    await store.delete('/owner')
    await closeShown()
    await store.put('/held', new Response(account))
    return true
  })
  if (!held || !('BroadcastChannel' in window)) return
  // Another tab may be sure of its session, and then gives the note back.
  const tabs = new BroadcastChannel(ownership)
  tabs.postMessage('held')
  tabs.close()
}

/** Notes this account, but only when the server confirms that its session is the current one. */
async function claim(request: Api, account: string) {
  if (!('serviceWorker' in navigator)) return
  const owner = await withNote((read) => read('/owner'))
  if (owner === account) return
  await holdOwner(owner)
  // Without a worker nothing was ever turned on here, so there is nothing to protect.
  if (await navigator.serviceWorker.getRegistration('/')) await request('me')
  await withNote(async (read, store) => {
    if (await read('/owner')) return
    // Messages from the time in between only said that there is news. They are this account's.
    if ((await read('/held')) !== account) await closeShown()
    await store.delete('/held')
    await store.put('/owner', new Response(account))
  })
}

/** Notes whose browser this is, for as long as the page belongs to that account. */
export function keepOwner(request: Api, account: string) {
  const run = () => void claim(request, account).catch(() => {})
  run()
  if (!('BroadcastChannel' in window)) return
  const tabs = new BroadcastChannel(ownership)
  tabs.onmessage = run
  return () => tabs.close()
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
      return fromBrowser(
        worker.pushManager.subscribe({
          userVisibleOnly: true,
          applicationServerKey: keyBytes(key),
        })
      )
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
