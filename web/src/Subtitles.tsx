import { useEffect, useState, type RefObject } from 'react'
import { Captions } from 'lucide-react'
import { useQuery } from '@tanstack/react-query'
import './subtitles.css'

type Option = { index: number; language: string }
type Props = { src: string; offset: number; video: RefObject<HTMLMediaElement | null> }

export default function Subtitles({ src, offset, video }: Props) {
  const [selected, select] = useState('')
  const [failed, setFailed] = useState(false)
  const path = src + '/subtitles'
  const { data } = useQuery({
    queryKey: ['subtitles', src],
    queryFn: async ({ signal }) => {
      const response = await fetch(path, { signal, credentials: 'same-origin', redirect: 'error' })
      if (!response.ok) return []
      return (await response.json()) as Option[]
    },
    retry: false,
  })
  const active = data?.find((option) => selected === String(option.index))
  useEffect(() => {
    select('')
    setFailed(false)
  }, [src])
  useEffect(() => {
    const node = video.current
    if (!node || !active) return
    const el = document.createElement('track')
    el.kind = 'subtitles'
    el.label = active.language
    el.srclang = active.language
    el.onload = () => {
      const list = el.track.cues
      if (list && offset > 0) {
        for (const cue of Array.from(list)) {
          if (cue.endTime <= offset) {
            el.track.removeCue(cue)
            continue
          }
          cue.startTime = Math.max(0, cue.startTime - offset)
          cue.endTime -= offset
        }
      }
      el.track.mode = 'showing'
    }
    el.onerror = () => {
      setFailed(true)
      select('')
    }
    el.src = path + '/' + active.index
    node.append(el)
    el.track.mode = 'hidden'
    return () => {
      el.onload = null
      el.onerror = null
      el.track.mode = 'disabled'
      el.remove()
    }
  }, [active, offset, path, video])
  if (!data?.length) return null
  return (
    <label
      className="cc-option"
      title={failed ? 'Subtitles unavailable' : 'Subtitles'}
      data-active={!!active}
    >
      <Captions aria-hidden="true" />
      <select
        aria-label="Subtitles"
        value={selected}
        onChange={(e) => {
          setFailed(false)
          select(e.target.value)
        }}
      >
        <option value="">{failed ? 'Could not load subtitles' : 'Subtitles off'}</option>
        {data.map((t, i) => (
          <option value={t.index} key={t.index}>
            {t.language === 'und' ? 'Track' : t.language.toUpperCase()} · {i + 1}
          </option>
        ))}
      </select>
    </label>
  )
}
