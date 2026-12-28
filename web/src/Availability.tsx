import { CheckCircle2, CircleDashed, CircleDot } from 'lucide-react'
import type { LibraryItem } from './types'

export type Owned = Partial<Pick<LibraryItem, 'partial' | 'hasFile' | 'requested'>>

export function Availability({ movie }: { movie: Owned }) {
  const label = movie.partial
    ? 'Partial'
    : movie.hasFile
      ? 'Available'
      : movie.requested
        ? 'Requested'
        : 'Missing'
  const Icon = movie.partial ? CircleDot : movie.hasFile ? CheckCircle2 : CircleDashed
  return (
    <span
      className={
        'availability ' + (movie.partial ? 'partial' : movie.hasFile ? 'complete' : 'missing')
      }
      title={label}
    >
      <Icon />
      <span>{label}</span>
    </span>
  )
}
