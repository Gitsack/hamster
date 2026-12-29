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

/** Stops messages and takes away what an account left on the lock screen. */
async function forget() {
  const worker = await navigator.serviceWorker.getRegistration('/')
  for (const shown of (await worker?.getNotifications()) ?? []) shown.close()
  await (await worker?.pushManager.getSubscription())?.unsubscribe()
}

// Signing in, turning on and signing out change the same subscription. One at a time.
let last: Promise<unknown> = Promise.resolve()
function inOrder<T>(run: () => Promise<T>): Promise<T> {
  const result = last.then(run, run)
  last = result.catch(() => {})
  return result
}

/**
 * Whether this browser sends push messages to the account that is open. When it was
 * someone else's, their messages end here.
 */
export function checkPush(request: Api) {
  return inOrder(async () => {
    const subscription = await current()
    if (!subscription) return { active: false, showTitles: false }
    const state = await request<{ active: boolean; showTitles: boolean }>('me/push/check', {
      endpoint: subscription.endpoint,
    })
    if (!state.active) await forget()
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
  return inOrder(async () => {
    // Starts over, so a subscription of an earlier account or server key is never reused.
    await forget()
    await navigator.serviceWorker.register('/sw.js')
    const worker = await navigator.serviceWorker.ready
    const subscription = await worker.pushManager.subscribe({
      userVisibleOnly: true,
      applicationServerKey: keyBytes(key),
    })
    try {
      await register(request, subscription, false)
    } catch (error) {
      await subscription.unsubscribe()
      throw error
    }
    return true
  })
}

export function showPushTitles(request: Api, showTitles: boolean) {
  return inOrder(async () => {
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
  return inOrder(async () => {
    const subscription = await current()
    if (!subscription) return
    try {
      await request('me/push', { endpoint: subscription.endpoint }, undefined, 'DELETE')
    } catch {
      // The push service tells the server on the next message that this address is gone.
    }
    await forget()
  })
}
