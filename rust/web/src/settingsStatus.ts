import type { Page } from './navigation'

export type Overview = {
  enabledMediaTypes: string[]
  hasTmdbApiKey: boolean
  counts: {
    folders: number
    profiles: number
    formats: number
    lists: number
    indexers: number
    prowlarr: boolean
    clients: number
    users: number
    admins: number
    targets: number
    failedHooks: number
    failedNotifications: number
  }
}
export type Health = { level: string; rootFolders: { status: string }[] }
type Status = { text: string; issue?: boolean; suffix?: string }

function count(n: number, noun: string) {
  return n + ' ' + noun + (n === 1 ? '' : 's')
}

export function settingsStatus(
  data: Overview | undefined,
  health: Health | undefined,
  offline: number,
  name: string
) {
  const status: Partial<Record<Page, Status>> = { Account: { text: name } }
  if (health) {
    const missing = health.rootFolders.filter((f) => f.status !== 'ok').length
    status.System = missing
      ? { text: count(missing, 'folder') + ' unreachable', issue: true }
      : health.level === 'ok'
        ? { text: 'Checks passed' }
        : { text: 'Check server health', issue: true }
  }
  if (!data) return status
  const { counts: c, enabledMediaTypes: media } = data
  const needsKey = media.some((t) => t === 'movies' || t === 'tv') && !data.hasTmdbApiKey
  status.Media = !c.folders
    ? { text: 'No root folders', issue: true }
    : needsKey
      ? { text: 'TMDB key missing', issue: true }
      : { text: count(media.length, 'media type') + ' · ' + count(c.folders, 'folder') }
  status.Quality = c.profiles
    ? { text: count(c.profiles, 'profile') + ' · ' + count(c.formats, 'format') }
    : { text: 'No quality profiles', issue: true }
  status.Discovery = { text: count(c.lists, 'active list') }
  status.Indexers =
    !c.prowlarr && !c.indexers
      ? { text: 'No search sources', issue: true }
      : {
          text: [c.indexers && c.indexers + ' direct', c.prowlarr && 'Prowlarr']
            .filter(Boolean)
            .join(' · '),
        }
  status['Download clients'] = offline
    ? { text: offline + ' unreachable', issue: true }
    : c.clients
      ? { text: count(c.clients, 'enabled client') }
      : { text: 'No enabled clients', issue: true }
  const failed = c.failedHooks + c.failedNotifications
  status.Integrations = failed
    ? {
        text: failed + ' failed in 24h',
        issue: true,
        suffix: c.failedHooks ? '' : '/notifications',
      }
    : { text: count(c.targets, 'enabled target') }
  status.Users = { text: count(c.users, 'user') + ' · ' + count(c.admins, 'admin') }
  return status
}
