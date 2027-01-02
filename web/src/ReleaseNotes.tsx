import { Info } from 'lucide-react'
import './release-notes.css'

/** Why the server ranked an accepted release lower. Notes never reject one. */
export function ReleaseNotes({ notes }: { notes?: string[] }) {
  if (!notes?.length) return null
  return (
    <ul className="release-notes">
      {notes.map((note) => (
        <li key={note}>
          <Info aria-hidden="true" />
          <span>{note}</span>
        </li>
      ))}
    </ul>
  )
}
