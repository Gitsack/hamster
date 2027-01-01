import type { Api } from './api'
import { ApiError } from './apiError.ts'
import type { User } from './types'

/** Sends a request that acts only for this session. The server answers 412 for any other. */
export type Send = <T>(
  path: string,
  body?: object,
  signal?: AbortSignal,
  method?: string,
  session?: string
) => Promise<T>

/** Sent by the page itself. Nobody waits for these, so nobody is told that one was refused. */
const automatic = (path: string, body?: object) =>
  path === 'watch-providers/batch' ||
  // Only a person takes a title off the dashboard.
  (path === 'user/resume' && !(body && 'hide' in body))

const name = (user: User) => user.fullName || user.email

/**
 * Keeps what a page changes with the account that it shows. Tabs share one cookie, so another
 * tab can sign someone else in at any time. A refused change is only sent again when the server
 * says that the same account has a new session, and then only for that session.
 */
export function ownChanges(send: Send, user: User | null, replaced: (by: User) => void): Api {
  if (!user) return send
  let session = user.session
  let checking: Promise<User> | undefined
  async function whoNow() {
    checking ??= send<User>('me', undefined, AbortSignal.timeout(10000)).finally(() => {
      checking = undefined
    })
    try {
      return await checking
    } catch (error) {
      // Signed out: the sign-in form is already there.
      if (error instanceof Error && error.name === 'Error') throw error
      throw new Error('Not saved. Hamster couldn’t check who is signed in. Try again.')
    }
  }
  return async (path, body, signal, method = body === undefined ? 'GET' : 'POST') => {
    if (method === 'GET') return send(path, body, signal, method)
    for (let attempt = 1; ; attempt++) {
      const used = session
      try {
        return await send(path, body, signal, method, used)
      } catch (error) {
        if (!used || !(error instanceof ApiError) || error.status !== 412) throw error
      }
      const me = await whoNow()
      if (me.id !== user.id) {
        if (!automatic(path, body)) replaced(me)
        throw new Error(
          'Not saved. This browser is now signed in as ' + name(me) + ', not ' + name(user) + '.'
        )
      }
      if (attempt === 3 || !me.session)
        throw new Error('Not saved. Your sign-in changed at the same time. Try again.')
      session = me.session
    }
  }
}
