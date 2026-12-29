import { useId, useRef, useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Check, ExternalLink, Files, Inbox, Pencil, Search, Undo2 } from 'lucide-react'
import { ActivityNavigation } from './Activity'
import { useActivityCounts } from './DownloadSummary'
import { CatalogCover } from './CatalogCover'
import { asDetail, type RecordData } from './catalog'
import EditItem from './EditItem'
import Enrich from './Enrich'
import { ReleaseDialog } from './ReleaseDialog'
import { reportsPath } from './ReportProblem'
import { TimeAgo } from './TimeAgo'
import type { Context } from './Tools'
import { fixesFor, groupReports, reasonLabel, type Fix, type Problem, type Report } from './reports'
import './reports.css'

type List = { items: Report[]; total: number }

/** Administrators answer everyone's reports here. Members follow their own. */
export default function Reports({ context }: { context: Context }) {
  const { request, user, writable } = context
  const cache = useQueryClient()
  const counts = useActivityCounts(request, user)
  const resolved = user.isAdmin && location.hash.split('?')[0].endsWith('/resolved')
  const [notice, setNotice] = useState<{ text: string; view: string; ids?: string[] }>()
  const [error, setError] = useState('')
  const view = user.isAdmin ? (resolved ? 'resolved' : 'open') : 'mine'
  const list = useQuery({
    queryKey: ['reports', user.id, view],
    queryFn: ({ signal }) =>
      request<List>(user.isAdmin ? 'reports?resolved=' + resolved : 'me/reports', undefined, signal),
    refetchOnMount: 'always',
    refetchInterval: 60000,
  })
  async function change(path: string, body: { ids: string[]; reply?: string }, text: string) {
    setError('')
    setNotice(undefined)
    try {
      await request('reports/' + path, body)
      setNotice({ text, view, ids: path === 'resolve' ? body.ids : undefined })
      return true
    } catch (e) {
      setError((e as Error).message)
      return false
    } finally {
      await cache.invalidateQueries({ queryKey: ['reports'] })
    }
  }
  const items = list.data?.items ?? []
  const problems = groupReports(items)
  return (
    <section className="activity-panel reports">
      <ActivityNavigation tab="Reports" user={user} counts={counts.data} request={request} />
      {user.isAdmin ? (
        <nav className="subtabs activity-switch" aria-label="Report status">
          <a href={reportsPath} aria-current={resolved ? undefined : 'page'}>
            Open
          </a>
          <a href={reportsPath + '/resolved'} aria-current={resolved ? 'page' : undefined}>
            Resolved
          </a>
        </nav>
      ) : (
        <p>Problems you reported. Only you and administrators can see them.</p>
      )}
      {notice?.view === view && (
        <div className="report-notice">
          <p role="status">{notice.text}</p>
          {notice.ids && (
            <button onClick={() => change('reopen', { ids: notice.ids! }, 'Reopened.')}>
              <Undo2 />
              Undo
            </button>
          )}
        </div>
      )}
      {(error || list.error) && (
        <p role="alert">
          {error || list.error?.message} <button onClick={() => list.refetch()}>Retry</button>
        </p>
      )}
      {list.isPending && <p role="status">Loading reports…</p>}
      {list.data && !problems.length && (
        <div className="activity-clear">
          <Inbox />
          <strong>{resolved ? 'Nothing resolved yet' : 'No open reports'}</strong>
          <p>
            {user.isAdmin
              ? 'Anyone can choose “Report a problem” on a title, in the player or in the reader.'
              : 'Something wrong with a title? Open it and choose “Report a problem”.'}
          </p>
        </div>
      )}
      {!!problems.length && (
        <ul className="activity-list">
          {problems.map((problem) => (
            <ProblemRow
              key={problem.key}
              problem={problem}
              context={context}
              manage={user.isAdmin && writable}
              resolve={(ids, reply) => change('resolve', { ids, reply }, 'Marked as resolved.')}
              reopen={(ids) => change('reopen', { ids }, 'Reopened.')}
            />
          ))}
        </ul>
      )}
      {list.data && list.data.total > items.length && (
        <p>
          Showing the latest {items.length} of {list.data.total.toLocaleString()} reports.
        </p>
      )}
    </section>
  )
}

function ProblemRow({
  problem,
  context,
  manage,
  resolve,
  reopen,
}: {
  problem: Problem
  context: Context
  manage: boolean
  resolve: (ids: string[], reply: string) => Promise<boolean>
  reopen: (ids: string[]) => Promise<boolean>
}) {
  const { reports, related } = problem
  const first = reports[0]
  const { section, itemId, title, partTitle } = first
  const closed = !!first.resolvedAt
  const ids = reports.map((r) => r.id)
  const row = useRef<HTMLLIElement>(null)
  const [answering, setAnswering] = useState(false)
  const [busy, setBusy] = useState(false)
  const reply = useId()
  async function run(work: () => Promise<boolean>) {
    if (busy) return
    setBusy(true)
    if (await work()) setAnswering(false)
    setBusy(false)
  }
  function next() {
    const all = [...row.current!.parentElement!.querySelectorAll<HTMLElement>('[data-item]')]
    const same = all.filter((e) => e.dataset.item === itemId)
    same[(same.indexOf(row.current!) + 1) % same.length].focus()
  }
  const name = [title, partTitle].filter(Boolean).join(' · ')
  return (
    <li ref={row} className="report" data-item={itemId} tabIndex={-1} aria-label={name}>
      <CatalogCover section={section} src={first.cover} />
      <div className="report-main">
        <strong>
          {first.inLibrary ? <a href={'#/' + section + '/' + itemId}>{title}</a> : title}
        </strong>
        {partTitle && <p className="report-part">{partTitle}</p>}
        <ul className="report-lines">
          {reports.map((report) => (
            <li key={report.id}>
              <b>{reasonLabel(report.reason, section, report.kind)}</b>
              {report.note && <q>{report.note}</q>}
              <small>
                {report.reporter && report.reporter + ' · '}
                <TimeAgo date={report.createdAt} />
              </small>
            </li>
          ))}
        </ul>
        {related > 0 && (
          <button className="report-related" onClick={next}>
            {related === 1 ? 'Another problem' : related + ' other problems'} with this title
          </button>
        )}
        {!first.inLibrary && <p>No longer in the library.</p>}
        {(closed || first.reply) && (
          <p className="report-reply" data-closed={closed}>
            {closed && <Check />}
            <span>
              {closed && (
                <b>
                  Resolved <TimeAgo date={first.resolvedAt!} />
                  {first.resolvedBy && ' by ' + first.resolvedBy}
                </b>
              )}
              {first.reply && <span>{first.reply}</span>}
            </span>
          </p>
        )}
        {!context.user.isAdmin && !closed && <p className="report-open">Waiting for an answer</p>}
        {manage && closed && (
          <div className="report-actions">
            <button disabled={busy} onClick={() => run(() => reopen(ids))}>
              <Undo2 />
              Reopen
            </button>
          </div>
        )}
        {manage && !closed && (
          <div className="report-actions">
            {first.inLibrary && <Fixes reports={reports} context={context} />}
            <button
              className={answering ? undefined : 'primary'}
              aria-expanded={answering}
              onClick={() => setAnswering(!answering)}
            >
              <Check />
              Resolve
            </button>
          </div>
        )}
        {manage && !closed && answering && (
          <form
            onSubmit={(event: FormEvent<HTMLFormElement>) => {
              event.preventDefault()
              const text = String(new FormData(event.currentTarget).get('reply'))
              void run(() => resolve(ids, text))
            }}
          >
            <label htmlFor={reply}>
              Reply to {[...new Set(reports.map((r) => r.reporter))].join(', ')} (optional)
            </label>
            <textarea
              id={reply}
              name="reply"
              rows={2}
              maxLength={500}
              autoFocus
              defaultValue={first.reply ?? ''}
            />
            <div className="report-actions">
              <button className="primary" disabled={busy}>
                {busy ? 'Saving…' : 'Mark as resolved'}
              </button>
              <button type="button" disabled={busy} onClick={() => setAnswering(false)}>
                Cancel
              </button>
            </div>
          </form>
        )}
      </div>
    </li>
  )
}

/** Shortcuts to the tools a title already has. Each asks before it changes anything. */
function Fixes({ reports, context }: { reports: Report[]; context: Context }) {
  const { request, refresh } = context
  const { section, itemId: id, partId, partTitle, title, cover, hasFile } = reports[0]
  const [open, setOpen] = useState<Fix>()
  const href = '#/' + section + '/' + id
  const detail = useQuery({
    queryKey: ['report-item', section, id],
    enabled: open === 'edit',
    queryFn: async ({ signal }) =>
      asDetail(section, await request<RecordData>(section + '/' + id, undefined, signal)),
    staleTime: 0,
  })
  const close = () => setOpen(undefined)
  const buttons: Record<Fix, React.ReactNode> = {
    releases: (
      <button key="releases" aria-haspopup="dialog" onClick={() => setOpen('releases')}>
        <Search />
        Find releases
      </button>
    ),
    metadata: (
      <Enrich
        key="metadata"
        label="Refresh metadata"
        writable
        item={{ id, title }}
        {...{ request, section, refresh }}
      />
    ),
    edit: (
      <button key="edit" aria-haspopup="dialog" onClick={() => setOpen('edit')}>
        <Pencil />
        Edit
      </button>
    ),
    files: (
      <a key="files" href={href + '?files'}>
        <Files />
        Files
      </a>
    ),
  }
  const fixes = fixesFor(reports)
  return (
    <>
      {fixes.map((fix) => buttons[fix])}
      {!fixes.length && (
        <a href={href}>
          <ExternalLink />
          Open title
        </a>
      )}
      {open === 'releases' && (
        <ReleaseDialog
          request={request}
          writable
          initialQuery={title}
          initialEpisode={
            section === 'tvshows' && partId
              ? { id: partId, code: partTitle?.split(' · ')[0] ?? '' }
              : undefined
          }
          image={cover}
          hasFile={hasFile}
          target={{ section, id }}
          close={() => {
            close()
            refresh()
          }}
        />
      )}
      {open === 'edit' && detail.isError && <p role="alert">{detail.error.message}</p>}
      {open === 'edit' && detail.data && !detail.isFetching && (
        <EditItem item={detail.data} close={close} {...{ request, section, refresh }} />
      )}
    </>
  )
}
