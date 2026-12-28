import {
  CircleDashed,
  Award,
  Users,
  Folder,
  Globe,
  CloudDownload,
  Telescope,
  Music2,
  Link2,
  MonitorPlay,
  FilePenLine,
  ListPlus,
  Copy,
  Sliders,
  BookMarked,
  Tags as TagIcon,
  Cable,
  ListFilter,
  Send,
  Heart,
  LayoutGrid,
  CalendarDays,
  Compass,
  HardDrive,
  Database,
  Workflow,
  Radio,
  Activity as Pulse,
  Search as Lens,
  Settings2,
  FolderInput,
  SlidersHorizontal,
} from 'lucide-react'
export const pages = {
  'Overview': LayoutGrid,
  'Media': Folder,
  'Quality': Award,
  'Discovery': Telescope,
  'Indexers': Globe,
  'Download clients': CloudDownload,
  'Users': Users,
  'Missing': CircleDashed,
  'Tracks': Music2,
  'Watchlist': BookMarked,
  'Requests': Send,
  'For you': Heart,
  'Calendar': CalendarDays,
  'Activity': Pulse,
  'Discover': Compass,
  'Releases': Lens,
  'Imports': FolderInput,
  'Tags': TagIcon,
  'Formats': Sliders,
  'Connections': Link2,
  'Naming': FilePenLine,
  'Playback': MonitorPlay,
  'Versions': Copy,
  'Lists': ListPlus,
  'Review': ListFilter,
  'Settings': Settings2,
  'Prowlarr': Radio,
  'Integrations': Cable,
  'Storage': Database,
  'Automation': Workflow,
  'System': HardDrive,
  'Account': SlidersHorizontal,
}
export type Page = keyof typeof pages
/** What the address bar can point at. Not found is a screen, but never a destination. */
export type Route = Page | 'Not found'
const publicPages: Page[] = [
  'Overview',
  'Missing',
  'Tracks',
  'For you',
  'Watchlist',
  'Requests',
  'Calendar',
  'Activity',
  'Discover',
  'Account',
]

export function toolRoute(part: string, slug: string, admin: boolean) {
  if (part === 'requests') return 'Requests'
  if (part !== 'tools') return
  const available = admin ? (Object.keys(pages) as Page[]) : publicPages
  return available.find((key) => toolSlug(key) === slug)
}

export function toolSlug(page: Page) {
  return page.toLowerCase().replaceAll(' ', '-')
}

export function pageHref(page: Page) {
  return page === 'Requests' ? '#/requests' : '#/tools/' + toolSlug(page)
}
