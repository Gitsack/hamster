import { AArrowDown, AArrowUp } from 'lucide-react'
import { sizes, type TextView } from './epub'

export function Choice<T extends string>({
  label,
  value,
  choices,
  pick,
}: {
  label: string
  value: T
  choices: Record<T, string>
  pick: (value: T) => void
}) {
  return (
    <div className="reader-choice">
      <span>{label}</span>
      <div className="toggle" role="group" aria-label={label}>
        {(Object.keys(choices) as T[]).map((key) => (
          <button key={key} aria-pressed={key === value} onClick={() => pick(key)}>
            {choices[key]}
          </button>
        ))}
      </div>
    </div>
  )
}

/** How the text of an EPUB looks. */
export function TextOptions({
  view,
  paper,
  change,
}: {
  view: TextView
  paper: NonNullable<TextView['paper']>
  change: (next: Partial<TextView>) => void
}) {
  const size = (by: number) =>
    change({ size: Math.min(sizes.most, Math.max(sizes.least, view.size + by)) })
  return (
    <>
      <div className="reader-choice">
        <span>Text size</span>
        <div className="toggle" role="group" aria-label="Text size">
          <button
            aria-label="Smaller text"
            aria-disabled={view.size <= sizes.least}
            onClick={() => size(-sizes.step)}
          >
            <AArrowDown />
          </button>
          <output aria-label="Text size">{view.size}</output>
          <button
            aria-label="Larger text"
            aria-disabled={view.size >= sizes.most}
            onClick={() => size(sizes.step)}
          >
            <AArrowUp />
          </button>
        </div>
      </div>
      <Choice
        label="Theme"
        value={paper}
        choices={{ light: 'Light', sepia: 'Sepia', dark: 'Dark' }}
        pick={(paper) => change({ paper })}
      />
      <Choice
        label="Font"
        value={view.font}
        choices={{ serif: 'Serif', sans: 'Sans' }}
        pick={(font) => change({ font })}
      />
      <Choice
        label="Line spacing"
        value={view.spacing}
        choices={{ tight: 'Tight', normal: 'Normal', wide: 'Wide' }}
        pick={(spacing) => change({ spacing })}
      />
      <Choice
        label="Margins"
        value={view.margins}
        choices={{ narrow: 'Narrow', normal: 'Normal', wide: 'Wide' }}
        pick={(margins) => change({ margins })}
      />
      <Choice
        label="Layout"
        value={view.layout}
        choices={{ pages: 'Pages', scroll: 'Scrolling' }}
        pick={(layout) => change({ layout })}
      />
    </>
  )
}
