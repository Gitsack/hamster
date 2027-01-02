import './file-quality.css'

/** The name a file's quality was read from. Hamster does not measure it. */
export type QualityOrigin = {
  from: 'release' | 'file'
  name?: string
  source?: string | null
}
type Props = { quality?: unknown; origin?: QualityOrigin | null }

export function FileQuality({ quality, origin }: Props) {
  if (typeof quality !== 'string' || !quality) return null
  const from = origin?.from === 'release' ? 'release name' : 'original file name'
  return (
    <div className="file-quality">
      <span className="file-quality-value">{quality}</span>
      {origin && origin.source === null && <span>Source not stated</span>}
      <span>{origin ? 'Read from the ' + from + ', not measured' : 'Origin not recorded'}</span>
      {origin?.name && <code>{origin.name}</code>}
    </div>
  )
}
