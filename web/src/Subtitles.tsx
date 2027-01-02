import { useEffect, useId, useRef, useState, type RefObject } from 'react'
import { Captions, Search } from 'lucide-react'
import { useQueryClient } from '@tanstack/react-query'
import { SubtitleDialog } from './SubtitleDialog'
import {
  subtitleRequest,
  trackPath,
  useSubtitleOptions,
  useSubtitleTracks,
} from './subtitleQueries'
import {
  captionLine,
  cueTimes,
  fullLanguages,
  languageName,
  missingLanguages,
  missingText,
  shifted,
  timingText,
  trackDetails,
  type SubtitleTrack,
} from './subtitleTracks'
import './subtitles.css'

type Props = {
  src: string
  title: string
  offset: number
  video: RefObject<HTMLMediaElement | null>
}
type Cues = { track: TextTrack; list: { cue: TextTrackCue; start: number; end: number }[] }
const steps = [
  [-1000, '−1 s', 'Show 1 second earlier'],
  [-100, '−0.1 s', 'Show 0.1 seconds earlier'],
  [100, '+0.1 s', 'Show 0.1 seconds later'],
  [1000, '+1 s', 'Show 1 second later'],
] as const

/** Set every cue to its place. Cues that ended before the stream starts are left out. */
function place({ track, list }: Cues, by: number) {
  for (const { cue } of list) if (cue.track) track.removeCue(cue)
  for (const { cue, start, end } of list) {
    const times = cueTimes(start, end, by)
    if (!times) continue
    cue.startTime = times.start
    cue.endTime = times.end
    track.addCue(cue)
  }
}

/** Move captions out from under the menu, or back to their usual place. */
function raise({ list }: Cues, line?: number) {
  for (const { cue } of list) {
    const text = cue as VTTCue
    text.snapToLines = line == null
    text.line = line ?? 'auto'
  }
}

export default function Subtitles({ src, title, offset, video }: Props) {
  const cache = useQueryClient()
  const menu = useId()
  const button = useRef<HTMLButtonElement>(null)
  const [selected, select] = useState('')
  const [failed, setFailed] = useState(false)
  const [finding, setFinding] = useState(false)
  const { data } = useSubtitleTracks(src)
  const options = useSubtitleOptions()
  const active = data?.find((track) => track.id === selected)
  const id = active?.id
  const timing = active?.offset ?? 0
  const cues = useRef<Cues>(undefined)
  // Seconds from the times in the file to the times of the media element.
  const by = timing / 1000 - offset
  const latest = useRef(by)
  latest.current = by
  const panel = useRef<HTMLDivElement>(null)
  const [open, setOpen] = useState(false)
  const line = useRef<number>(undefined)
  useEffect(() => {
    const element = panel.current
    if (!open || !element) return
    const observer = new ResizeObserver(() => {
      const box = video.current?.getBoundingClientRect()
      line.current = box && captionLine(box, element.getBoundingClientRect())
      if (cues.current) raise(cues.current, line.current)
    })
    observer.observe(element)
    return () => {
      observer.disconnect()
      line.current = undefined
      if (cues.current) raise(cues.current)
    }
  }, [open, video])
  useEffect(() => {
    select('')
    setFailed(false)
  }, [src])
  useEffect(() => {
    const node = video.current
    if (!node || !id) return
    const el = document.createElement('track')
    el.kind = 'subtitles'
    el.label = active.language
    el.srclang = active.language
    el.onload = () => {
      const list = Array.from(el.track.cues ?? [], (cue) => ({
        cue,
        start: cue.startTime,
        end: cue.endTime,
      }))
      cues.current = { track: el.track, list }
      raise(cues.current, line.current)
      place(cues.current, latest.current)
      el.track.mode = 'showing'
    }
    el.onerror = () => {
      setFailed(true)
      select('')
    }
    el.src = trackPath(src, id)
    node.append(el)
    el.track.mode = 'hidden'
    return () => {
      cues.current = undefined
      el.onload = null
      el.onerror = null
      el.track.mode = 'disabled'
      el.remove()
    }
  }, [id, offset, src, video])
  useEffect(() => {
    if (cues.current) place(cues.current, by)
  }, [by])

  // Several taps in a row are saved once.
  const unsaved = useRef<{ path: string; offset: number }>(undefined)
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined)
  function save() {
    clearTimeout(timer.current)
    const change = unsaved.current
    unsaved.current = undefined
    if (!change) return
    // Without the server the timing still applies until the player closes.
    void subtitleRequest(change.path + '/timing', {
      method: 'PUT',
      body: { offset: change.offset },
      keepalive: true,
    }).catch(() => {})
  }
  useEffect(() => save, [id, src])
  function move(to: number) {
    if (!active) return
    cache.setQueryData<SubtitleTrack[]>(['subtitles', src], (tracks) =>
      tracks?.map((track) => (track.id === active.id ? { ...track, offset: to } : track))
    )
    if (!options?.writable) return
    unsaved.current = { path: trackPath(src, active.id), offset: to }
    clearTimeout(timer.current)
    timer.current = setTimeout(save, 600)
  }

  const missing = data ? missingLanguages(options?.preferred ?? [], fullLanguages(data)) : []
  if (!data?.length && !options?.canAdd && !missing.length) return null
  function choose(track: string) {
    setFailed(false)
    select(track)
  }
  return (
    <div className="cc-option" data-active={!!active}>
      <button
        type="button"
        ref={button}
        className="icon"
        aria-label="Subtitles"
        title={failed ? 'Subtitles unavailable' : 'Subtitles'}
        data-missing={!!missing.length || undefined}
        popoverTarget={menu}
      >
        <Captions />
      </button>
      <div
        id={menu}
        ref={panel}
        popover="auto"
        role="group"
        aria-label="Subtitle options"
        className="cc-menu"
        onToggle={(e) => setOpen(e.newState === 'open')}
        onBeforeToggle={(e) => {
          if (e.newState !== 'open') return
          const rect = button.current!.getBoundingClientRect()
          const style = e.currentTarget.style
          style.right = Math.max(12, innerWidth - rect.right) + 'px'
          style.bottom = innerHeight - rect.top + 8 + 'px'
          style.maxHeight = Math.max(120, Math.min(rect.top - 20, innerHeight * 0.6)) + 'px'
        }}
      >
        {failed && <p role="alert">Could not load these subtitles.</p>}
        <fieldset>
          <legend className="sr">Subtitles</legend>
          <label>
            <input
              type="radio"
              name={menu}
              checked={!active}
              onChange={() => choose('')}
            />
            <span>Off</span>
          </label>
          {data?.map((track) => {
            const details = trackDetails(track)
            return (
              <label key={track.id}>
                <input
                  type="radio"
                  name={menu}
                  checked={track.id === id}
                  onChange={() => choose(track.id)}
                />
                <span>
                  {languageName(track.language)}
                  {details && <small>{details}</small>}
                </span>
              </label>
            )
          })}
        </fieldset>
        {!!missing.length && <p className="subtitle-missing">{missingText(missing)}</p>}
        {active && (
          <div className="cc-timing" role="group" aria-label="Subtitle timing">
            <p>
              <span role="status">{timingText(timing)}</span>
              <button type="button" disabled={!timing} onClick={() => move(0)}>
                Reset
              </button>
            </p>
            <div>
              {steps.map(([step, text, label]) => (
                <button
                  type="button"
                  key={step}
                  aria-label={label}
                  title={label}
                  onClick={() => move(shifted(timing, step))}
                >
                  {text}
                </button>
              ))}
            </div>
          </div>
        )}
        {options?.canAdd && (
          <button
            type="button"
            className="cc-find"
            aria-haspopup="dialog"
            onClick={(e) => {
              e.currentTarget.closest<HTMLElement>('[popover]')?.hidePopover()
              setFinding(true)
            }}
          >
            <Search /> Find subtitles
          </button>
        )}
      </div>
      {finding && (
        <SubtitleDialog src={src} title={title} close={() => setFinding(false)} added={choose} />
      )}
    </div>
  )
}
