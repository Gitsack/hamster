import type { Page } from './navigation'

type Destination = [page: Page, name: string, terms: string, suffix?: string]

// Search local labels, never account data, server addresses or credentials.
const destinations: Destination[] = [
  [
    'Media',
    'Libraries & folders',
    'root directory paths storage movies tv music books enable TMDB API key',
  ],
  ['Naming', 'File naming', 'media rename patterns tracks episodes'],
  ['Playback', 'Playback & subtitles', 'media video transcoding ffmpeg captions language'],
  ['Versions', 'Video versions', 'media copies alternate profiles'],
  ['Tags', 'Tags', 'media labels'],
  ['Quality', 'Quality profiles', 'cutoff upgrades resolution'],
  ['Formats', 'Custom formats', 'quality release scoring rules'],
  ['Discovery', 'Streaming services', 'discovery region availability providers'],
  ['Lists', 'Import lists', 'discovery sync'],
  ['Connections', 'Connected accounts', 'connections discovery simkl justwatch'],
  ['Indexers', 'Indexers', 'newznab priority sources search test'],
  ['Prowlarr', 'Prowlarr', 'sync indexers test connections'],
  [
    'Download clients',
    'Download clients',
    'usenet torrent sabnzbd nzbget qbittorrent deluge transmission rtorrent test connections',
  ],
  ['Integrations', 'Webhooks', 'integrations notifications events history'],
  [
    'Integrations',
    'Notifications',
    'integrations events push browser requests telegram slack discord ntfy gotify pushover history',
    '/notifications',
  ],
  [
    'Integrations',
    'Media servers',
    'integrations jellyfin plex emby refresh notifications',
    '/mediaservers',
  ],
  ['Users', 'Users & access', 'administrator permissions members household local network access login lan'],
  ['Automation', 'Automation', 'downloads manual assisted automatic upgrades retry missing failed stalled block replace'],
  ['Storage', 'Storage', 'capacity copies duplicates largest disk space quality artwork'],
  ['System', 'Server health', 'system database status folders'],
  ['System', 'Scheduled tasks', 'system background jobs monitor', '/tasks'],
  ['System', 'Backups', 'system restore archive database recovery', '/backups'],
  ['Account', 'Profile', 'personal display mode theme dark light sorting password api keys notifications push device'],
  ['Activity', 'Download queue', 'activity transfers pause resume'],
  ['Activity', 'Failed downloads', 'activity errors archive', '/failed'],
  ['Activity', 'Importing', 'activity stuck imports', '/importing'],
  ['Activity', 'History', 'activity events', '/history'],
  ['Activity', 'Problem reports', 'activity reported problems inbox', '/reports'],
  ['Imports', 'Imports', 'activity folders browse'],
  ['Review', 'Unmatched files', 'review activity imports'],
  ['Calendar', 'Calendar', 'releases agenda dates ical'],
  ['Watchlist', 'Watchlist', 'saved'],
  ['Requests', 'My requests', 'progress ready approved declined alerts'],
  ['Overview', 'Dashboard', 'continue playing tonight overview coming soon'],
  ['For you', 'For you', 'picks recommendations'],
  ['Missing', 'Missing', 'wanted incomplete'],
  ['Tracks', 'Tracks', 'songs music'],
  ['Discover', 'Search', 'explore discover trailers'],
  ['Settings', 'Settings overview', 'configuration'],
]

export function findSettings(query: string) {
  const tokens = query.toLowerCase().trim().split(/\s+/)
  return destinations.filter(([page, name, terms]) => {
    const text = [page, name, terms].join(' ').toLowerCase()
    return tokens.every((word) => text.includes(word))
  })
}
