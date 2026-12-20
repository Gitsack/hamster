import { ChevronRight } from 'lucide-react'
import { pages, toolSlug, type Page } from './navigation'
import type { Context } from './Tools'
import { Services } from './Related'

export const labels: Partial<Record<Page, string>> = {
  Overview: 'Dashboard',
  Discover: 'Search',
  Releases: 'Direct search',
  Account: 'Profile',
  Integrations: 'Notifications',
  Users: 'Users & access',
  Formats: 'Custom formats',
  Lists: 'Import lists',
}
export const titleFor = (page: Page) => labels[page] ?? page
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
      { page: 'Users', description: 'Household members and administrator access' },
      { page: 'System', description: 'Server health, scheduled tasks and backups' },
    ],
  },
  {
    name: 'Personal',
    items: [{ page: 'Account', description: 'Display name, sorting, password and API keys' }],
  },
]
export function settingsArea(page?: Page) {
  return (
    page &&
    settingsGroups
      .flatMap((g) => g.items)
      .find((item) => item.page === page || item.tabs?.includes(page))
  )
}
export function SettingsOverview() {
  return (
    <section className="settings-overview" aria-label="Settings overview">
      {settingsGroups.map((group) => (
        <section key={group.name}>
          <h2>{group.name}</h2>
          {group.items.map(({ page, description }) => {
            const Icon = pages[page]
            return (
              <a key={page} href={'#/tools/' + toolSlug(page)}>
                <Icon />
                <span>
                  <strong>{titleFor(page)}</strong>
                  <small>{description}</small>
                </span>
                <ChevronRight />
              </a>
            )
          })}
        </section>
      ))}
    </section>
  )
}

export function SettingsTabs({ page }: { page: Page }) {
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
