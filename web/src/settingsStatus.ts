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

export type SetupStep = {
  key: 'folders' | 'metadata' | 'quality' | 'indexers' | 'clients' | 'household'
  label: string
  detail: string
  href: string
  done: boolean
  optional?: boolean
}

/** First-run checklist from the same overview facts the Settings page flags. */
export function setupSteps(data: Overview): SetupStep[] {
  const { counts: c, enabledMediaTypes: media } = data
  const steps: SetupStep[] = [
    {
      key: 'folders',
      label: 'Add a library folder',
      detail: 'Where Hamster finds and files your media',
      href: '#/tools/media',
      done: c.folders > 0,
    },
  ]
  if (media.some((t) => t === 'movies' || t === 'tv'))
    steps.push({
      key: 'metadata',
      label: 'Add a TMDB API key',
      detail: 'Titles, artwork and release dates for movies and TV',
      href: '#/tools/media',
      done: data.hasTmdbApiKey,
    })
  steps.push(
    {
      key: 'quality',
      label: 'Create a quality profile',
      detail: 'Which releases are good enough to download',
      href: '#/tools/quality',
      done: c.profiles > 0,
    },
    {
      key: 'indexers',
      label: 'Connect an indexer or Prowlarr',
      detail: 'Where Hamster searches for releases',
      href: '#/tools/indexers',
      done: c.indexers > 0 || c.prowlarr,
    },
    {
      key: 'clients',
      label: 'Enable a download client',
      detail: 'The Usenet or torrent client that downloads grabs',
      href: '#/tools/download-clients',
      done: c.clients > 0,
    },
    {
      key: 'household',
      label: 'Invite your household',
      detail: 'Accounts for the people who request and watch',
      href: '#/tools/users',
      done: c.users > 1,
      optional: true,
    }
  )
  return steps
}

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
