import type { ReactNode } from 'react'
import { useQuery } from '@tanstack/react-query'
import { CircleAlert, Clock3, Flag, FolderInput, FolderX, UserCheck } from 'lucide-react'
import type { Api } from './api'
import type { Context } from './Tools'
import { useActivityCounts } from './DownloadSummary'
import { reportsPath, useOpenReports } from './ReportProblem'
import './needs-you.css'

type Health = { level: string; rootFolders: { name: string; status: string }[] }

export function useFolderHealth(request: Api, enabled: boolean) {
  return useQuery({
    queryKey: ['system', 'health-summary'],
    queryFn: ({ signal }) => request<Health>('system/health-summary', undefined, signal),
    enabled,
    refetchInterval: 60000,
  })
}

/**
 * Everything waiting for an administrator's decision, each with a link to where it is
 * settled. Mount it for administrators only: its queries are refused for anyone else.
 */
export function NeedsYou({ context, stuck = [] }: { context: Context; stuck?: string[] }) {
  const { request, user } = context
  const activity = useActivityCounts(request, user).data
  const reports = useOpenReports(request, user)
  const folders = useFolderHealth(request, true).data?.rootFolders ?? []
  const unreachable = folders.filter((folder) => folder.status !== 'ok')
  // Shares the review page's data, so approving there updates the count here.
  const requests = useQuery({
    queryKey: ['recommendations', user.id, 'watchlist', 'requests/pending'],
    queryFn: ({ signal }) =>
      request<{ items: { status: string }[] }>('requests/pending', undefined, signal),
    refetchInterval: 60000,
  })
  // A request whose download failed is already counted with the downloads.
  const pending = requests.data?.items.filter((item) => item.status === 'pending').length ?? 0
  const all: {
    count: number
    one: string
    many: string
    href: string
    icon: ReactNode
    detail?: string
  }[] = [
    {
      count: pending,
      one: 'request to approve',
      many: 'requests to approve',
      href: '#/tools/watchlist/pending',
      icon: <UserCheck />,
    },
    {
      count: activity?.failed ?? 0,
      one: 'failed download',
      many: 'failed downloads',
      href: '#/tools/activity/failed?severity=attention',
      icon: <CircleAlert />,
    },
    {
      count: activity?.stalled ?? 0,
      one: 'stalled download',
      many: 'stalled downloads',
      href: '#/tools/activity',
      icon: <Clock3 />,
    },
    {
      count: activity?.stuckImporting ?? 0,
      one: 'stuck import',
      many: 'stuck imports',
      href: '#/tools/activity/importing',
      icon: <FolderInput />,
      detail: stuck.join(', '),
    },
    {
      count: unreachable.length,
      one: 'unreachable folder',
      many: 'unreachable folders',
      href: '#/tools/system',
      icon: <FolderX />,
      detail: unreachable.map((folder) => folder.name).join(', ') + ' · imports paused',
    },
    {
      count: reports,
      one: 'open report',
      many: 'open reports',
      href: reportsPath,
      icon: <Flag />,
    },
  ]
  const items = all.filter((item) => item.count > 0)
  if (!items.length) return null
  const total = items.reduce((sum, item) => sum + item.count, 0)
  return (
    <section className="needs-you" aria-labelledby="needs-you-title">
      <h2 id="needs-you-title">
        Needs you <span>{total.toLocaleString()}</span>
      </h2>
      <ul>
        {items.map(({ count, one, many, href, icon, detail }) => (
          <li key={one}>
            <a href={href}>
              {icon}
              <span>
                <strong>{count.toLocaleString()}</strong> {count === 1 ? one : many}
                {detail && <small title={detail}>{detail}</small>}
              </span>
            </a>
          </li>
        ))}
      </ul>
    </section>
  )
}
