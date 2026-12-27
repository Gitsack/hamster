import { preference } from './preferences'

type Request = { mediaType: string; externalId: string; createdAt: string; available: boolean }
const key = (user: string) => 'hamster.requests.seen.' + user
const token = (i: Request) => [i.mediaType, i.externalId, i.createdAt].join('/')
let snapshot: string | null = null
let dismissed = new Set<string>()
function seen(user: string) {
  const raw = preference(key(user))
  if (raw !== snapshot) {
    snapshot = raw
    try {
      const parsed = JSON.parse(raw ?? '[]')
      dismissed = new Set(Array.isArray(parsed) ? parsed : [])
    } catch {
      dismissed.clear()
    }
  }
  return dismissed
}
export function isNewRequest(user: string, item: Request) {
  return item.available && !seen(user).has(token(item))
}
export function markRequestsSeen(user: string, items: Request[]) {
  preference(key(user), JSON.stringify(items.filter((i) => i.available).map(token)))
}
