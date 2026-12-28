import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { useActivityCounts } from './DownloadSummary'
import { SettingsFinder } from './SettingsFinder'
import { settingsStatus, type Health, type Overview } from './settingsStatus'
import './settings.css'
import { CircleAlert, RefreshCw, ChevronRight } from 'lucide-react'
import { pages, toolSlug, type Page, type Route } from './navigation'
import type { Context } from './Tools'
import { Services } from './Related'

export const labels: Partial<Record<Route, string>> = {
  Overview: 'Dashboard',
  Discover: 'Search',
  Releases: 'Direct search',
  Account: 'Profile',
  Integrations: 'Notifications',
  Users: 'Users & access',
  Formats: 'Custom formats',
  Lists: 'Import lists',
  'Not found': 'Page not found',
}
export const titleFor = (page: Route) => labels[page] ?? page
type Area = { page: Page; description: string; tabs?: Page[] }
export const settingsGroups: { name: string; items: Area[] }[] = [
  {
    name: 'Library',
    items: [
      {
        page: 'Media',
        description: 'Libraries, folders, file naming, playback and tags',
        tabs: ['Media', 'Naming', 'Playback', 'Versions', 'Tags'],
      },
      {
        page: 'Quality',
        description: 'Profiles, cutoff rules and custom formats',
        tabs: ['Quality', 'Formats'],
      },
      {
        page: 'Discovery',
        description: 'Streaming services, import lists and connected accounts',
        tabs: ['Discovery', 'Lists', 'Connections'],
      },
    ],
  },
  {
    name: 'Downloading',
    items: [
      {
        page: 'Indexers',
        description: 'Search sources, priorities and Prowlarr',
        tabs: ['Indexers', 'Prowlarr'],
      },
      { page: 'Automation', description: 'Missing requests, retries and upgrades' },
      { page: 'Download clients', description: 'Usenet and torrent clients' },
    ],
  },
  {
    name: 'Connect',
    items: [
      { page: 'Integrations', description: 'Event notifications, webhooks and media servers' },
    ],
  },
  {
    name: 'System',
    items: [
      { page: 'Users', description: 'Members, administrators and local network access' },
      { page: 'Storage', description: 'Space, large files and extra copies' },
      { page: 'System', description: 'Server health, scheduled tasks and backups' },
    ],
  },
  {
    name: 'Personal',
    items: [{ page: 'Account', description: 'Display name, sorting, password and API keys' }],
  },
]
export function settingsArea(page?: Route) {
  return (
    page &&
    settingsGroups
      .flatMap((g) => g.items)
      .find((item) => item.page === page || item.tabs?.some((tab) => tab === page))
  )
}
export function SettingsOverview({ context }: { context: Context }) {
  const { request, user } = context
  const [issuesOnly, setIssuesOnly] = useState(false)
  const summary = useQuery({
    queryKey: ['settings-overview', user.id],
    queryFn: ({ signal }) => request<Overview>('settings/overview', undefined, signal),
    staleTime: 0,
  })
  const health = useQuery({
    queryKey: ['system', 'health-summary'],
    queryFn: ({ signal }) => request<Health>('system/health-summary', undefined, signal),
  })
  const counts = useActivityCounts(request, user)
  const status = settingsStatus(
    summary.isError ? undefined : summary.data,
    health.isError ? undefined : health.data,
    counts.isError ? 0 : (counts.data?.unreachable?.length ?? 0),
    user.fullName || user.email
  )
  const queries = [summary, health, counts]
  const busy = queries.some((q) => q.isFetching)
  const unavailable = queries.some((q) => q.isError)
  const issues = Object.values(status).filter((row) => row.issue).length
  const filtered = issuesOnly && issues > 0 && !unavailable
  return (
    <section className="settings-overview" aria-label="Settings overview">
      <div className="settings-tools">
        <SettingsFinder variant="overview" context={context} />
        <button
          className="icon"
          aria-label="Refresh settings status"
          title="Refresh status"
          disabled={busy}
          onClick={() => queries.forEach((q) => void q.refetch())}
        >
          <RefreshCw />
        </button>
      </div>
      {unavailable && (
        <p role="alert">Some status checks are unavailable. You can still open each page.</p>
      )}
      {issues > 0 && !unavailable && (
        <button
          className="settings-attention"
          aria-pressed={filtered}
          onClick={() => setIssuesOnly(!filtered)}
        >
          <CircleAlert /> {issues} {issues === 1 ? 'area needs' : 'areas need'} attention{' '}
          <span>{filtered ? 'Show all' : 'Show issues'}</span>
        </button>
      )}
      {settingsGroups.map((group) => {
        const items = group.items.filter((item) => !filtered || status[item.page]?.issue)
        if (!items.length) return null
        return (
          <section key={group.name}>
            <h2>{group.name}</h2>
            {items.map(({ page, description }) => {
              const Icon = pages[page]
              const fact = status[page]
              return (
                <a key={page} href={'#/tools/' + toolSlug(page) + (fact?.suffix ?? '')}>
                  <Icon />
                  <span>
                    <strong>{titleFor(page)}</strong>
                    <small>{description}</small>
                  </span>
                  {fact && (
                    <span className="settings-fact" data-issue={!!fact.issue}>
                      {fact.issue && <CircleAlert />}
                      {fact.text}
                    </span>
                  )}
                  <ChevronRight />
                </a>
              )
            })}
          </section>
        )
      })}
    </section>
  )
}

export function SettingsTabs({ page }: { page: Route }) {
  const area = settingsArea(page)
  if (!area?.tabs) return null
  return (
    <nav className="section-tabs" aria-label={area.page + ' settings'}>
      {area.tabs.map((item) => (
        <a
          key={item}
          href={'#/tools/' + toolSlug(item)}
          aria-current={page === item ? 'page' : undefined}
        >
          {item === 'Media'
            ? 'Libraries'
            : item === 'Quality'
              ? 'Profiles'
              : item === 'Discovery'
                ? 'Streaming'
                : titleFor(item)}
        </a>
      ))}
    </nav>
  )
}

export function DiscoverySettings({ context }: { context: Context }) {
  return (
    <section className="stream-settings">
      <h2>Streaming services</h2>
      <p>
        Choose your region and the services you use. Hamster checks availability as movies and TV
        shows come into view.
      </p>
      <Services request={context.request} writable={context.writable} expandedByDefault />
    </section>
  )
}
