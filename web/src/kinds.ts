import type { ItemDetail, LibraryItem, Section } from './types'

// Several kinds of media share one library. The names match the API.
export const kindLabels: Record<string, string> = {
  movie: 'Movies',
  music_video: 'Music videos',
  ebook: 'Books',
  audiobook: 'Audiobooks',
  author: 'Authors',
  comic: 'Comics',
  manga: 'Manga',
  magazine: 'Magazines',
}
export const kindNames: Record<string, string> = {
  movie: 'Movie',
  music_video: 'Music video',
  ebook: 'Book',
  audiobook: 'Audiobook',
  author: 'Author',
  comic: 'Comic',
  manga: 'Manga',
  magazine: 'Magazine',
}
const order = Object.keys(kindLabels)

export function isSeries(kind?: string) {
  return kind === 'comic' || kind === 'manga' || kind === 'magazine'
}
export function issueLabel(kind: string | undefined, count: number) {
  const unit = kind === 'manga' ? 'volume' : isSeries(kind) ? 'issue' : 'book'
  return count + ' ' + unit + (count === 1 ? '' : 's')
}

// Offer a choice only when this library holds more than one kind.
export function kindChoices(items: LibraryItem[]) {
  const counts = new Map<string, number>()
  for (const { kind } of items) if (kind) counts.set(kind, (counts.get(kind) ?? 0) + 1)
  if (counts.size < 2) return []
  return order
    .filter((kind) => counts.has(kind))
    .map((kind) => ({ kind, label: kindLabels[kind], count: counts.get(kind)! }))
}
export function activeKind(choices: ReturnType<typeof kindChoices>, selected?: string) {
  return choices.find((choice) => choice.kind === selected)?.kind ?? choices[0]?.kind
}
export function detailTitle(section: Section, item: { kind?: string } | undefined, name: string) {
  if (section === 'authors' && isSeries(item?.kind))
    return kindNames[item!.kind!] + ' series details'
  return (kindNames[item?.kind ?? ''] ?? name) + ' details'
}
/**
 * Words to look for on indexers, the same as the server uses for Best match. Only movie releases
 * reliably name their year, and many indexers require every word. Issue titles already contain
 * the series name.
 */
export function releaseQuery(item: LibraryItem & Partial<ItemDetail>, section: Section) {
  if (isSeries(item.kind)) return item.title
  const year = section === 'movies' && item.year
  return [item.creator?.title, item.title, year].filter(Boolean).join(' ')
}
