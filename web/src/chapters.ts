export type Chapter = { title: string; start: number; end: number }

/** Index of the chapter playing at a position, or -1 ahead of the first one. */
export function chapterAt(chapters: Chapter[], position: number) {
  // A seek to a mark may land a few milliseconds ahead of it.
  return chapters.filter((chapter) => chapter.start <= position + 0.25).length - 1
}

/** Back to the start of this chapter, or to the one before when it has only just begun. */
export function previousChapter(chapters: Chapter[], position: number) {
  const index = chapterAt(chapters, position)
  const current = chapters[index]
  if (current && position - current.start > 3) return current.start
  return chapters[index - 1]?.start ?? 0
}

export function nextChapter(chapters: Chapter[], position: number): number | undefined {
  return chapters[chapterAt(chapters, position) + 1]?.start
}

/** Whether playback, and not a seek, moved on to another chapter. */
export function chapterEnded(chapters: Chapter[], from: number, to: number) {
  return to > from && to - from < 5 && chapterAt(chapters, to) > chapterAt(chapters, from)
}
