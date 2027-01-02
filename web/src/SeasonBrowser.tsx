import { useContext, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { useQueryClient } from '@tanstack/react-query'
import {
  CheckCircle2,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  CircleMinus,
  CirclePlus,
  Clock3,
  Layers,
  X,
  Download,
} from 'lucide-react'
import type { Api } from './api'
import { RefreshShow, TvRemoval } from './TvRemoval'
import type { Season } from './seasons'
import { useOverflow } from './useOverflow'
import { useLeftover } from './useLeftover'
import './seasons.css'
import { artworkBox, artworkUrl } from './artwork'

function breakdown(s: Season) {
  return [s.active && s.active + ' downloading', s.pending && s.pending + ' requested']
    .filter(Boolean)
    .join(' · ')
}

function coverage(s: Season) {
  return [s.owned + '/' + s.total + ' on disk', breakdown(s)].filter(Boolean).join(' · ')
}

function SeasonInfo({ season: s }: { season: Season }) {
  const extra = breakdown(s)
  const Icon = s.owned === s.total ? CheckCircle2 : s.active ? Download : s.pending ? Clock3 : null
  return (
    <>
      {artworkUrl(s.poster, 'thumb') && (
        <img
          key={s.poster}
          src={artworkUrl(s.poster, 'thumb')}
          width={artworkBox.poster.width}
          height={artworkBox.poster.height}
          loading="lazy"
          decoding="async"
          referrerPolicy="no-referrer"
          alt=""
          onError={(e) => (e.currentTarget.hidden = true)}
        />
      )}
      <span className="season-info">
        <strong>
          {s.name}
          {Icon && (
            <Icon className={s.owned === s.total ? 'owned' : s.active ? 'active' : 'pending'} />
          )}
        </strong>
        <small title={coverage(s)}>
          {s.owned}/{s.total} on disk{extra && <span> · {extra}</span>}
        </small>
        <span className="season-meter" aria-hidden="true">
          {[s.owned, s.active, s.pending].map((n, i) => (
            <span key={i} style={{ width: (n / s.total) * 100 + '%' }} />
          ))}
        </span>
      </span>
    </>
  )
}

function SeasonNav({
  seasons,
  current,
  choose,
  searching,
}: {
  seasons: Season[]
  current: Season
  choose: (n: number) => void
  searching: boolean
}) {
  const ref = useRef<HTMLButtonElement>(null)
  const list = useRef<HTMLDivElement>(null)
  const { back, next, move } = useOverflow(list, seasons)
  useEffect(() => {
    const tab = ref.current
    if (!tab) return
    const list = tab.parentElement!
    // Only scroll the season list. Opening details must leave the title visible.
    if (
      tab.offsetLeft < list.scrollLeft ||
      tab.offsetLeft + tab.offsetWidth > list.scrollLeft + list.clientWidth
    )
      list.scrollLeft = tab.offsetLeft - 4
    if (
      tab.offsetTop < list.scrollTop ||
      tab.offsetTop + tab.offsetHeight > list.scrollTop + list.clientHeight
    )
      list.scrollTop = tab.offsetTop - 4
  }, [current.number])
  return (
    <div className="season-nav" data-back={back} data-next={next}>
      <div ref={list} className="season-tabs" role="group" aria-label="Season">
        {seasons.map((s, index) => (
          <button
            key={s.number}
            aria-label={s.name}
            aria-description={coverage(s)}
            tabIndex={s === current ? 0 : -1}
            onKeyDown={(event) => {
              if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return
              const steps: Record<string, number> = {
                ArrowRight: index + 1,
                ArrowDown: index + 1,
                ArrowUp: index - 1,
                ArrowLeft: index - 1,
                Home: 0,
                End: seasons.length - 1,
              }
              const next = steps[event.key]
              if (next === undefined) return
              event.preventDefault()
              if (!seasons[next]) return
              const buttons = event.currentTarget.parentElement!.querySelectorAll('button')
              buttons[next].focus({ preventScroll: true })
              choose(seasons[next].number)
            }}
            aria-pressed={!searching && current === s}
            onClick={() => choose(s.number)}
            ref={s === current ? ref : undefined}
          >
            <SeasonInfo season={s} />
          </button>
        ))}
      </div>
      {back && (
        <button className="season-scroll" aria-label="Previous seasons" onClick={() => move(-1)}>
          <ChevronLeft />
        </button>
      )}
      {next && (
        <button className="season-scroll" aria-label="More seasons" onClick={() => move(1)}>
          <ChevronRight />
        </button>
      )}
    </div>
  )
}

function SeasonPicker({
  title,
  seasons,
  close,
  submit,
  progress,
  error,
}: {
  title: string
  seasons: Season[]
  close: () => void
  submit: (seasons: Season[]) => void
  progress: string
  error: string
}) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [picked, setPicked] = useState<number[]>([])
  const available = seasons.filter((s) => s.remaining)
  const selected = available.filter((s) => picked.includes(s.number))
  const regular = available.filter((s) => s.number > 0)
  const remaining = selected.reduce((sum, s) => sum + s.remaining, 0)
  const upcoming = selected.reduce((sum, s) => sum + s.upcoming, 0)
  useLayoutEffect(() => {
    const element = dialog.current!
    element.showModal()
    return () => element.close()
  }, [])
  return createPortal(
    <dialog
      className="season-picker"
      ref={dialog}
      aria-label="Request seasons"
      onCancel={(e) => {
        e.preventDefault()
        if (!progress) close()
      }}
    >
      <div className="picker-heading">
        <div>
          <h2>Request seasons</h2>
          <p>{title}</p>
        </div>
        <button
          className="icon"
          aria-label="Close season selection"
          disabled={!!progress}
          onClick={close}
        >
          <X />
        </button>
      </div>
      <div className="picker-tools">
        <button
          disabled={!!progress || !regular.length}
          onClick={() => setPicked(regular.map((s) => s.number))}
        >
          All regular seasons
        </button>
        <button disabled={!!progress || !selected.length} onClick={() => setPicked([])}>
          Clear
        </button>
      </div>
      <div className="picker-list" role="group" aria-label="Seasons">
        {seasons.map((s) => (
          <label key={s.number}>
            <input
              type="checkbox"
              aria-label={s.name}
              aria-description={coverage(s) + (s.remaining ? ' · ' + s.remaining + ' new' : '')}
              checked={!!s.remaining && picked.includes(s.number)}
              disabled={!!progress || !s.remaining}
              onChange={(e) =>
                setPicked(
                  e.target.checked ? [...picked, s.number] : picked.filter((n) => n !== s.number)
                )
              }
            />
            <SeasonInfo season={s} />
            <span className="picker-count">
              {s.remaining
                ? s.remaining + ' new'
                : s.owned === s.total
                  ? 'On disk'
                  : s.active
                    ? 'In progress'
                    : 'Requested'}
            </span>
          </label>
        ))}
      </div>
      <footer>
        {error && <p role="alert">{error}</p>}
        <p role="status">
          {progress ||
            (remaining
              ? remaining +
                ' new episode' +
                (remaining === 1 ? '' : 's') +
                (upcoming ? ' · ' + upcoming + ' upcoming' : '')
              : 'Select the seasons you want to request.')}
        </p>
        <button
          className="primary"
          disabled={!remaining || !!progress}
          onClick={() => submit(selected)}
        >
          <CirclePlus />
          {selected.length
            ? 'Request ' + selected.length + (selected.length === 1 ? ' season' : ' seasons')
            : 'Request seasons'}
        </button>
      </footer>
    </dialog>,
    document.body
  )
}

export function SeasonBrowser({
  title,
  showId,
  tmdbId,
  request,
  seasons,
  current,
  choose,
  busy,
  onBusy,
  searching,
  watched,
  mark,
  header,
  children,
}: {
  /** Watched episodes in the current season. */
  watched: number
  mark: ReactNode
  title: string
  showId: string
  tmdbId?: number | string | null
  request?: Api
  seasons: Season[]
  current?: Season
  choose: (n: number) => void
  busy: boolean
  onBusy: (busy: boolean) => void
  searching: boolean
  header: ReactNode
  children: ReactNode
}) {
  const cache = useQueryClient()
  const refresh = useContext(RefreshShow)
  const [picker, setPicker] = useState(false)
  const [review, setReview] = useState<Season>()
  const [progress, setProgress] = useState('')
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const leftover = useLeftover(request, 'request')
  const layout = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!notice) return
    const timeout = setTimeout(() => setNotice(''), 5000)
    return () => clearTimeout(timeout)
  }, [notice])
  function navigate(n: number) {
    if (!busy) reset()
    choose(n)
    const element = layout.current
    if (element && element.getBoundingClientRect().top < 64)
      element.scrollIntoView({ block: 'start' })
  }
  const multiple = seasons.length > 1
  const canPick = request && multiple && seasons.some((s) => s.remaining)
  function reset() {
    setError('')
    setNotice('')
  }
  async function submit(selected: Season[]) {
    if (!request || !selected.length || busy) return
    onBusy(true)
    reset()
    let done = 0
    try {
      const wanted = { title, seasons: selected.map((s) => s.number) }
      if (!(await leftover.confirm({ kind: 'tv', id: String(tmdbId ?? showId), ...wanted })))
        return
      // Limit writes to one at a time. Each season takes the same show lock.
      for (const s of selected) {
        setProgress('Requesting ' + s.name + ' (' + (done + 1) + '/' + selected.length + ')…')
        await request('tvshows/' + showId + '/season/' + s.number + '/request', { requested: true })
        done++
      }
      setPicker(false)
      setNotice((done === 1 ? selected[0].name : done + ' seasons') + ' requested.')
    } catch (e) {
      setError(
        (done ? done + (done === 1 ? ' season' : ' seasons') + ' requested. ' : '') +
          selected[done].name +
          ': ' +
          (e as Error).message
      )
    } finally {
      refresh(selected.slice(0, done).map((s) => s.number))
      for (const queryKey of [
        ['episode-editor', showId],
        ['missing'],
        ['recommendations'],
        ['calendar'],
        ['dashboard'],
      ])
        void cache.invalidateQueries({ queryKey })
      setProgress('')
      onBusy(false)
    }
  }
  return (
    <>
      {leftover.sheet}
      <div className="season-header">
        <h2>
          {multiple ? 'Seasons' : 'Episodes'}
          {current && seasons.length > 5 && (
            <>
              <ChevronDown />
              <select
                aria-label="Season"
                value={current.number}
                onChange={(e) => navigate(Number(e.target.value))}
              >
                {seasons.map((s) => (
                  <option key={s.number} value={s.number}>
                    {s.name} · {coverage(s)}
                  </option>
                ))}
              </select>
            </>
          )}
        </h2>
        {header}
        {canPick && (
          <button
            className="primary"
            aria-haspopup="dialog"
            disabled={busy}
            onClick={() => {
              reset()
              setPicker(true)
            }}
          >
            <Layers />
            Request seasons
          </button>
        )}
      </div>
      {!picker && error && <p role="alert">{error}</p>}
      {!picker && (progress || notice) && <p role="status">{progress || notice}</p>}
      <div ref={layout} className="season-layout">
        {current && multiple && (
          <SeasonNav seasons={seasons} current={current} searching={searching} choose={navigate} />
        )}
        <div className="season-detail">
          {current && !searching && (
            <div className="season-focus">
              <div>
                <h2>{current.name}</h2>
                <small>
                  {coverage(current)}
                  {watched > 0 && ' · ' + watched + ' watched'}
                  {current.upcoming > 0 && ' · ' + current.upcoming + ' upcoming'}
                </small>
              </div>
              {request && !!current.remaining && (
                <button
                  aria-label="Request season"
                  aria-description={
                    current.remaining +
                    (current.remaining === 1 ? ' new episode in ' : ' new episodes in ') +
                    current.name
                  }
                  className={canPick ? 'request-current' : 'primary'}
                  disabled={busy}
                  onClick={() => submit([current])}
                >
                  <CirclePlus />
                  Request season <span>({current.remaining})</span>
                </button>
              )}
              {mark}
              {request && current.requested && (
                <button
                  className="unrequest-season"
                  aria-label="Unrequest season"
                  title="Unrequest season"
                  aria-haspopup="dialog"
                  disabled={busy}
                  onClick={() => {
                    reset()
                    setReview(current)
                  }}
                >
                  <CircleMinus />
                  {!current.remaining && 'Unrequest season'}
                </button>
              )}
            </div>
          )}
          {children}
        </div>
      </div>
      {picker && (
        <SeasonPicker
          title={title}
          seasons={seasons}
          close={() => {
            reset()
            setPicker(false)
          }}
          progress={progress}
          error={error}
          submit={submit}
        />
      )}
      {request && review && (
        <TvRemoval
          request={request}
          showId={showId}
          seasonNumber={review.number}
          close={() => setReview(undefined)}
          removed={(deleted) => {
            setReview(undefined)
            setNotice(
              review.name +
                ' unrequested. ' +
                (deleted
                  ? deleted + (deleted === 1 ? ' file' : ' files') + ' deleted from disk.'
                  : 'Files kept on disk.')
            )
            refresh()
          }}
        />
      )}
    </>
  )
}
