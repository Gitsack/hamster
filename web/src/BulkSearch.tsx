import { useEffect, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { CheckCircle2, Download, LoaderCircle, RefreshCw } from 'lucide-react'
import type { LibraryItem, Section } from './types'
import type { Context } from './Tools'
import { Sheet } from './Sheet'

/** Every title queries all indexers, so one run stays small and pauses in between. */
const LIMIT = 25
const PAUSE = 1000

type Match = {
  found: boolean
  /** Left out, because an administrator paused its automatic retries. */
  paused?: boolean
  message?: string
  confirmToken?: string
  client?: { name: string }
  release?: {
    title: string
    score: number
    indexer: string
    quality?: { name: string | null } | null
  }
}
type Row =
  | { state: 'checking' | 'sending' | 'queued' }
  | { state: 'match'; match: Match }
  | { state: 'none'; text: string }
  | { state: 'paused' }
  | { state: 'failed'; text: string }

/** Finds one release per title. Nothing is downloaded until the match is confirmed. */
export function BulkSearch({
  context,
  section,
  items,
  close,
}: {
  context: Context
  section: Section
  items: LibraryItem[]
  close: () => void
}) {
  const { request, refresh } = context
  const cache = useQueryClient()
  const [batch] = useState(() => items.slice(0, LIMIT))
  const [rows, setRows] = useState<Record<string, Row>>({})
  const [finished, setFinished] = useState(false)
  const [closing, setClosing] = useState(false)
  const sheet = useRef<'open' | 'closing' | 'closed'>('open')
  const set = (id: string, row: Row) => setRows((all) => ({ ...all, [id]: row }))
  const path = (id: string) => section + '/' + id + '/search'
  const reason = (e: unknown) => (e instanceof Error ? e.message : 'Check the server connection.')

  /** The run leaves out paused titles. Checking one by itself does not. */
  async function check(id: string, skipPaused: boolean, signal?: AbortSignal) {
    set(id, { state: 'checking' })
    try {
      const match = await request<Match>(path(id), skipPaused ? { skipPaused } : {}, signal)
      set(
        id,
        match.found && match.release
          ? { state: 'match', match }
          : match.paused
            ? { state: 'paused' }
            : { state: 'none', text: match.message || 'No eligible release.' }
      )
    } catch (e) {
      if (!signal?.aborted) set(id, { state: 'failed', text: reason(e) })
    }
  }
  useEffect(() => {
    const abort = new AbortController()
    sheet.current = 'open'
    void (async () => {
      for (const [index, item] of batch.entries()) {
        if (index) await new Promise((resolve) => setTimeout(resolve, PAUSE))
        if (abort.signal.aborted) return
        await check(item.id, true, abort.signal)
      }
      if (!abort.signal.aborted) setFinished(true)
    })()
    return () => {
      sheet.current = 'closed'
      abort.abort()
    }
    // The run belongs to the titles it was opened with.
  }, [])

  const matches = batch.flatMap(({ id }) => {
    const row = rows[id]
    return row?.state === 'match' ? [{ id, match: row.match }] : []
  })
  const sending = Object.values(rows).some((row) => row.state === 'sending')
  const paused = Object.values(rows).filter((row) => row.state === 'paused').length
  const checked = Object.values(rows).filter((row) => row.state !== 'checking').length - paused
  const left = paused ? ' Skipped ' + paused + ' with paused retries.' : ''
  async function download(chosen: typeof matches) {
    let failed = false
    for (const { id, match } of chosen) {
      if (sheet.current !== 'open') break
      set(id, { state: 'sending' })
      try {
        await request(path(id), { confirmToken: match.confirmToken })
        set(id, { state: 'queued' })
      } catch (e) {
        failed = true
        set(id, { state: 'failed', text: reason(e) })
      }
    }
    void cache.invalidateQueries({ queryKey: ['dashboard-queue'] })
    refresh()
    // Stay open when a download failed, so the reason is not lost.
    if (sheet.current !== 'closing') return
    if (!failed) return close()
    sheet.current = 'open'
    setClosing(false)
  }
  /** Lets the title being sent finish and skips the rest. Closing again does not wait. */
  function dismiss() {
    if (!sending || closing) return close()
    sheet.current = 'closing'
    setClosing(true)
  }

  return (
    <Sheet title="Find matches" close={dismiss}>
      <div className="bulk-search">
        <p role="status">
          {closing
            ? 'Closing after this download. The remaining matches are not sent.'
            : finished
              ? 'Checked ' + checked + '.' + left + ' Review the matches before downloading.'
              : 'Checked ' +
                checked +
                ' of ' +
                (batch.length - paused) +
                '.' +
                left +
                ' Keep this open until it finishes.'}
        </p>
        {items.length > batch.length && (
          <p>
            Only the first {batch.length} of {items.length.toLocaleString()} titles are checked, to
            go easy on your indexers.
          </p>
        )}
        {section === 'tvshows' && (
          <p>
            Each show is checked for its first missing requested episode whose retries are not paused.
          </p>
        )}
        {finished && matches.length > 1 && (
          <button className="primary" disabled={sending} onClick={() => void download(matches)}>
            <Download />
            Download all {matches.length}
          </button>
        )}
        <ul>
          {batch.map((item) => {
            const row = rows[item.id]
            const release = row?.state === 'match' ? row.match.release : undefined
            return (
              <li key={item.id}>
                <div>
                  <strong>{item.title}</strong>
                  {release && row.state === 'match' ? (
                    <>
                      <span className="bulk-release">{release.title}</span>
                      <small>
                        {[
                          release.quality?.name || 'Unknown quality',
                          release.score + ' pts',
                          release.indexer,
                          row.match.client && 'to ' + row.match.client.name,
                        ]
                          .filter(Boolean)
                          .join(' · ')}
                      </small>
                    </>
                  ) : row?.state === 'failed' ? (
                    <small role="alert">{row.text}</small>
                  ) : (
                    <small>
                      {!row
                        ? 'Waiting'
                        : row.state === 'none'
                          ? row.text
                          : row.state === 'paused'
                            ? 'Skipped, automatic retries paused'
                          : row.state === 'queued'
                            ? 'Added to queue'
                            : row.state === 'sending'
                              ? 'Sending…'
                              : 'Checking…'}
                    </small>
                  )}
                </div>
                {release && row.state === 'match' && (
                  <button
                    disabled={sending}
                    aria-label={'Download match for ' + item.title}
                    onClick={() => void download([{ id: item.id, match: row.match }])}
                  >
                    <Download />
                    Download
                  </button>
                )}
                {(row?.state === 'checking' || row?.state === 'sending') && (
                  <LoaderCircle className="spin" />
                )}
                {row?.state === 'queued' && <CheckCircle2 className="complete" />}
                {finished && row?.state === 'paused' && (
                  <button
                    aria-label={'Check ' + item.title + ' anyway'}
                    onClick={() => void check(item.id, false)}
                  >
                    Check anyway
                  </button>
                )}
                {finished && row?.state === 'failed' && (
                  <button
                    className="icon"
                    aria-label={'Check ' + item.title + ' again'}
                    title="Check again"
                    onClick={() => void check(item.id, false)}
                  >
                    <RefreshCw />
                  </button>
                )}
              </li>
            )
          })}
        </ul>
      </div>
    </Sheet>
  )
}
