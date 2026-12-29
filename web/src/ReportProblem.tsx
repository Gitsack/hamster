import { useEffect, useId, useLayoutEffect, useRef, useState, type FormEvent } from 'react'
import { createPortal } from 'react-dom'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { CircleCheck, Flag, X } from 'lucide-react'
import type { Api } from './api'
import { playingFile, reasonLabel, reasonsFor, type Reason, type Report } from './reports'
import { TimeAgo } from './TimeAgo'
import type { ItemDetail, Section, User } from './types'
import './reports.css'

export const reportsPath = '#/tools/activity/reports'

/** Things waiting for an administrator. Members are never asked for it. */
export function useOpenReports(request: Api | undefined, user: User | null) {
  const { data } = useQuery({
    queryKey: ['reports', user?.id, 'count'],
    enabled: !!request && !!user?.isAdmin,
    queryFn: ({ signal }) => request!<{ open: number }>('reports/count', undefined, signal),
    refetchInterval: 60000,
  })
  return data?.open ?? 0
}

export function OpenReports({ count }: { count: number }) {
  if (!count) return null
  return (
    <span className="open-reports">
      {count}
      <span className="sr"> open {count === 1 ? 'report' : 'reports'}</span>
    </span>
  )
}

type Subject = {
  section: Section
  title: string
  kind?: string | null
  hasFile: boolean
  id?: string
  playing?: { kind: string; id: string }
  parts?: { id: string; label: string; group?: string }[]
}

/** The button on a title's details, and the small one in the reader. */
export function ReportItem({
  request,
  item,
  section,
  compact,
}: {
  request: Api
  item: ItemDetail
  section: Section
  compact?: boolean
}) {
  const parts = (item.rows ?? []).flatMap((row) => {
    const id = section === 'tvshows' ? row.episodeId : row.trackId
    if (!id || !row.available) return []
    const label = section === 'tvshows' ? 'E' + row.episodeNumber + ' · ' + row.title : row.title
    return [{ id, label, group: row.group }]
  })
  return (
    <ReportButton
      request={request}
      compact={compact}
      subject={{
        section,
        id: item.id,
        title: item.title,
        kind: item.kind,
        hasFile: item.hasFile,
        parts,
      }}
    />
  )
}

export function ReportPlaying({
  request,
  src,
  title,
}: {
  request: Api
  src: string
  title: string
}) {
  const file = playingFile(src)
  if (!file) return null
  return <ReportButton compact request={request} subject={{ ...file, title, hasFile: true }} />
}

function ReportButton({
  request,
  subject,
  compact,
}: {
  request: Api
  subject: Subject
  compact?: boolean
}) {
  // Keep the subject: the next track may start while the form is open.
  const [open, setOpen] = useState<Subject>()
  return (
    <>
      <button
        type="button"
        className={compact ? 'icon' : 'report-problem'}
        aria-haspopup="dialog"
        aria-label={compact ? 'Report a problem' : undefined}
        title={compact ? 'Report a problem' : undefined}
        onClick={() => setOpen(subject)}
      >
        <Flag />
        {!compact && 'Report a problem'}
      </button>
      {open && <ReportDialog request={request} subject={open} close={() => setOpen(undefined)} />}
    </>
  )
}

function ReportDialog({
  request,
  subject,
  close,
}: {
  request: Api
  subject: Subject
  close: () => void
}) {
  const { section, kind, parts = [] } = subject
  const dialog = useRef<HTMLDialogElement>(null)
  const done = useRef<HTMLButtonElement>(null)
  const heading = useId()
  const cache = useQueryClient()
  const [part, setPart] = useState('')
  const [reason, setReason] = useState<Reason>()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  const [sent, setSent] = useState<{ merged: boolean }>()
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])
  useEffect(() => {
    if (sent) done.current?.focus()
  }, [sent])
  const own = useQuery({
    queryKey: ['reports', 'mine'],
    enabled: !!subject.id,
    queryFn: ({ signal }) => request<{ items: Report[] }>('me/reports', undefined, signal),
    staleTime: 0,
  })
  const waiting = (own.data?.items ?? []).filter((r) => r.itemId === subject.id && !r.resolvedAt)
  const choices = reasonsFor(section, { kind, hasFile: subject.hasFile, part: !!part })
  const groups = [...new Set(parts.map((p) => p.group))]
  async function send(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy || !reason) return
    const note = String(new FormData(event.currentTarget).get('note'))
    setBusy(true)
    setError('')
    try {
      const target = subject.playing
        ? { playing: subject.playing }
        : { section, id: subject.id, partId: part || null }
      setSent(await request<{ merged: boolean }>('reports', { ...target, reason, note }))
      void cache.invalidateQueries({ queryKey: ['reports'] })
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return createPortal(
    <dialog
      ref={dialog}
      className="report-dialog"
      aria-labelledby={heading}
      onCancel={(event) => {
        event.preventDefault()
        event.stopPropagation()
        close()
      }}
      // The player and the reader listen for shortcuts on the window.
      onKeyDown={(event) => event.stopPropagation()}
    >
      <header>
        <div>
          <h2 id={heading}>Report a problem</h2>
          <p>{subject.title}</p>
        </div>
        <button type="button" className="icon" aria-label="Close report" onClick={close}>
          <X />
        </button>
      </header>
      {sent ? (
        <div className="report-sent">
          <CircleCheck />
          <p role="status">
            {sent.merged
              ? 'You had already reported this, so it was added to that report.'
              : 'Thanks! An administrator will take a look.'}
          </p>
          <div>
            {subject.id && <a href={reportsPath}>See reports</a>}
            <button type="button" ref={done} className="primary" onClick={close}>
              Done
            </button>
          </div>
        </div>
      ) : (
        <form onSubmit={send}>
          {parts.length > 1 && (
            <label>
              Which {section === 'tvshows' ? 'episode' : 'track'}?
              <select
                value={part}
                onChange={(event) => {
                  setPart(event.target.value)
                  if (reason === 'missing') setReason(undefined)
                }}
              >
                <option value="">The whole {section === 'tvshows' ? 'show' : 'album'}</option>
                {groups.map((group) => (
                  <optgroup key={group} label={group}>
                    {parts
                      .filter((p) => p.group === group)
                      .map((p) => (
                        <option key={p.id} value={p.id}>
                          {p.label}
                        </option>
                      ))}
                  </optgroup>
                ))}
              </select>
            </label>
          )}
          <fieldset>
            <legend>What’s wrong?</legend>
            {choices.map((choice) => (
              <label key={choice}>
                <input
                  type="radio"
                  name="reason"
                  required
                  value={choice}
                  checked={reason === choice}
                  onChange={() => setReason(choice)}
                />
                {reasonLabel(choice, section, kind)}
              </label>
            ))}
          </fieldset>
          <label>
            {reason === 'other' ? 'What happened?' : 'Anything to add? (optional)'}
            <textarea name="note" rows={2} maxLength={500} required={reason === 'other'} />
          </label>
          {waiting.length > 0 && (
            <p className="report-waiting">
              You already reported:{' '}
              {waiting.map((r, i) => (
                <span key={r.id}>
                  {i > 0 && ', '}
                  {[r.partTitle, reasonLabel(r.reason, section, kind)].filter(Boolean).join(' · ')} (
                  <TimeAgo date={r.createdAt} />)
                </span>
              ))}
            </p>
          )}
          {error && <p role="alert">{error}</p>}
          <button className="primary" disabled={busy || !reason}>
            {busy ? 'Sending…' : 'Send report'}
          </button>
        </form>
      )}
    </dialog>,
    document.body
  )
}
