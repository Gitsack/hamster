import { useState, type FormEvent } from 'react'
import { Plus } from 'lucide-react'
import type { Guide } from './SeriesGuide'
import type { DetailRow } from './types'
import './tv-actions.css'

export default function AddEpisodes({
  guide,
  rows,
  current,
  onAdded,
}: {
  guide: Guide
  rows: DetailRow[]
  current: number
  onAdded: (n: number) => void
}) {
  const [adding, setAdding] = useState(!rows.length)
  function next(n: number) {
    return rows.reduce(
      (first, row) =>
        row.seasonNumber === n ? Math.max(first, (row.episodeNumber ?? 0) + 1) : first,
      1
    )
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    const fields = new FormData(event.currentTarget)
    const n = Number(fields.get('season'))
    const titles = String(fields.get('titles') ?? '')
      .trim()
      .split('\n')
      .map((s) => s.trim())
    const added = await guide.submit('season/' + n + '/episodes', {
      titles,
      firstEpisode: Number(fields.get('first')),
      requested: fields.has('requested'),
    })
    if (added) {
      setAdding(false)
      onAdded(n)
    }
  }

  if (!adding)
    return (
      <button disabled={guide.busy} onClick={() => setAdding(true)}>
        <Plus />
        Add episodes
      </button>
    )
  return (
    <form className="add-episodes" onSubmit={submit}>
      <div className="episode-fields">
        <label>
          Season
          <input
            name="season"
            type="number"
            defaultValue={current}
            min={0}
            max={999}
            required
            onChange={(event) => {
              const first = event.currentTarget.form?.elements.namedItem('first')
              if (first instanceof HTMLInputElement)
                first.value = String(next(event.target.valueAsNumber))
            }}
          />
        </label>
        <label>
          First episode
          <input
            name="first"
            type="number"
            defaultValue={next(current)}
            min={1}
            max={9999}
            required
          />
        </label>
      </div>
      <small>Enter a new season number to create one. Use 0 for specials.</small>
      <label>
        Episode titles, one per line
        <textarea name="titles" placeholder={'Pilot\nHome'} rows={4} required />
      </label>
      <label className="episode-check">
        <input name="requested" type="checkbox" />
        Request these episodes for download
      </label>
      <div className="episode-controls">
        <button type="submit" className="primary" disabled={guide.busy}>
          <Plus />
          Add episodes
        </button>
        {rows.length > 0 && (
          <button type="button" disabled={guide.busy} onClick={() => setAdding(false)}>
            Cancel
          </button>
        )}
      </div>
    </form>
  )
}
