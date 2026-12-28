import { useQuery } from '@tanstack/react-query'
import { ChevronLeft, ChevronRight, List } from 'lucide-react'
import { chapterAt, nextChapter, type Chapter } from './chapters'
import { clock } from './clock'

const none: Chapter[] = []

/** Chapters of an audiobook, movie or episode. Music has none. */
export function useChapters(src: string) {
  const { data } = useQuery({
    queryKey: ['chapters', src],
    enabled: /\/playback\/(audiobook|movie|episode)\//.test(src),
    queryFn: async ({ signal }) => {
      const response = await fetch(src + '/chapters', {
        signal,
        credentials: 'same-origin',
        redirect: 'error',
      })
      return response.ok ? ((await response.json()) as Chapter[]) : none
    },
    retry: false,
  })
  // One chapter over the whole file offers nothing to choose.
  return data && data.length > 1 ? data : none
}

export function ChapterMarks({ chapters, total }: { chapters: Chapter[]; total: number }) {
  return (
    <span className="chapter-marks" aria-hidden="true">
      {chapters
        .filter(({ start }) => start > 1 && start < total)
        .map(({ start }) => (
          <i key={start} style={{ left: (start / total) * 100 + '%' }} />
        ))}
    </span>
  )
}

export function PlayerChapters({
  chapters,
  position,
  seek,
  previous,
  next,
}: {
  chapters: Chapter[]
  position: number
  seek: (position: number) => void
  previous: () => void
  next: () => void
}) {
  if (!chapters.length) return null
  const index = Math.max(0, chapterAt(chapters, position))
  return (
    <div className="chapters" role="group" aria-label="Chapters">
      <button
        className="icon"
        aria-label="Previous chapter"
        title="Previous chapter (p)"
        onClick={previous}
      >
        <ChevronLeft />
      </button>
      <label title="Chapters">
        <List aria-hidden="true" />
        <span className="chapter-count" aria-hidden="true">
          {index + 1}/{chapters.length}
        </span>
        <span className="chapter-title" aria-hidden="true">
          {chapters[index].title}
        </span>
        <select
          aria-label="Chapter"
          value={index}
          onChange={(event) => seek(chapters[Number(event.target.value)].start)}
        >
          {chapters.map((chapter, i) => (
            <option key={i} value={i}>
              {i + 1}. {chapter.title} · {clock(chapter.start)}
            </option>
          ))}
        </select>
      </label>
      <button
        className="icon"
        aria-label="Next chapter"
        title="Next chapter (n)"
        disabled={nextChapter(chapters, position) === undefined}
        onClick={next}
      >
        <ChevronRight />
      </button>
    </div>
  )
}
