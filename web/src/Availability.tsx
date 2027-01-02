import { CheckCircle2, CircleDashed, CircleDot, Clock } from 'lucide-react'
import { releaseLabel } from './releaseDay'
import type { LibraryItem } from './types'

export type Owned = Partial<
  Pick<LibraryItem, 'partial' | 'hasFile' | 'requested' | 'upcoming' | 'releaseDate' | 'year'>
>

function state(movie: Owned) {
  if (movie.partial) return { label: 'Partial', name: 'partial', Icon: CircleDot }
  if (movie.hasFile) return { label: 'Available', name: 'complete', Icon: CheckCircle2 }
  if (movie.upcoming) return { label: 'Upcoming', name: 'upcoming', Icon: Clock }
  return {
    label: movie.requested ? 'Requested' : 'Missing',
    name: 'missing',
    Icon: CircleDashed,
  }
}

/** `dated` adds the release date of an upcoming film. Lists show it beside the title. */
export function Availability({ movie, dated }: { movie: Owned; dated?: boolean }) {
  const { label, name, Icon } = state(movie)
  const full = [label, name === 'upcoming' && releaseLabel(movie)].filter(Boolean).join(' · ')
  return (
    <span className={'availability ' + name} title={full}>
      <Icon />
      <span>{dated ? full : label}</span>
    </span>
  )
}
