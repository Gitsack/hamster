import type { Context } from './Tools'
import { pages, type Page, type Route } from './navigation'
import { LibraryBig, Menu } from 'lucide-react'
import { OpenReports, useOpenReports } from './ReportProblem'
import { NoticeBadge } from './RequestNotices'
import { SettingsFinder } from './SettingsFinder'

const tabs = {
  home: ['Overview', 'For you'],
  library: ['Missing', 'Tracks'],
  search: ['Discover', 'Releases'],
  activity: ['Activity', 'Review', 'Imports'],
} satisfies Record<string, Page[]>

/** Which tab a page belongs to. Library routes have no page; anything else is under More. */
function tabFor(page?: Route) {
  if (!page) return 'library'
  if (page === 'Not found') return
  return Object.entries(tabs).find(([, list]) => (list as Route[]).includes(page))?.[0] ?? 'more'
}

/** Phone navigation. More opens the full navigation drawer. */
export function TabBar({
  page,
  library,
  context,
  more,
}: {
  page?: Route
  library: string
  context?: Context
  more: () => void
}) {
  const active = tabFor(page)
  const reports = useOpenReports(context?.request, context?.user ?? null)
  const Home = pages.Overview
  const Activity = pages.Activity
  const current = (tab: string) => (active === tab ? 'page' : undefined)
  return (
    <nav className="tab-bar" aria-label="Tabs">
      <a href="#/tools/overview" aria-current={current('home')}>
        <Home />
        Home
        <NoticeBadge context={context} />
      </a>
      <a href={library} aria-current={current('library')}>
        <LibraryBig />
        Library
      </a>
      {context && <SettingsFinder context={context} variant="tab" active={active === 'search'} />}
      <a href="#/tools/activity" aria-current={current('activity')}>
        <Activity />
        Activity
        <OpenReports count={reports} />
      </a>
      <button aria-haspopup="dialog" data-active={active === 'more'} onClick={more}>
        <Menu />
        More
      </button>
    </nav>
  )
}
