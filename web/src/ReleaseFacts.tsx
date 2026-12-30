import { Fragment } from 'react'
import { ageInDays, formatAge, formatSize, knownSize, type Release } from './releases'
import { formatDate } from './formatDate'

/** The whole name, because it is the evidence. It may break after dots instead of mid-word. */
export function ReleaseTitle({ title, id }: { title: string; id?: string }) {
  return (
    <strong id={id}>
      {title.split(/(?<=[._])/).map((part, i) => (
        <Fragment key={i}>
          {part}
          <wbr />
        </Fragment>
      ))}
    </strong>
  )
}

/** The numbers people compare. A missing one says so instead of pretending to be zero. */
export function ReleaseMetrics({ release, seeders }: { release: Release; seeders: boolean }) {
  const torrent = release.protocol === 'torrent'
  const published = ageInDays(release) === null ? undefined : formatDate(release.published, 'long')
  const rows: [label: string, value: string | null, hint?: string][] = [
    ['Size', formatSize(knownSize(release))],
    ['Grabs', release.grabs == null ? null : release.grabs.toLocaleString()],
    ...(seeders
      ? [
          [
            'Seeders',
            release.seeders == null ? null : release.seeders.toLocaleString(),
            torrent ? undefined : 'Usenet has no seeders',
          ] as [string, string | null, string?],
        ]
      : []),
    ['Age', formatAge(release), published],
  ]
  return (
    <div className="release-metrics">
      {rows.map(([label, value, hint]) => (
        <div
          key={label}
          title={hint ?? (value === null ? 'Not reported by the indexer' : undefined)}
        >
          <span className="metric-label">{label} </span>
          <span className="metric-value" data-unknown={value === null}>
            {value ?? (
              <>
                <span aria-hidden="true">—</span>
                <span className="sr">{hint ?? 'not reported'}</span>
              </>
            )}
          </span>
        </div>
      ))}
    </div>
  )
}

export function ReleaseQuality({ release: r }: { release: Release }) {
  if (!r.quality) return null
  return (
    <>
      {[
        r.quality.name || 'Unknown quality',
        r.quality.codec,
        r.quality.hdr,
        r.quality.audioCodec,
        ...r.quality.languages,
      ]
        .filter(Boolean)
        .map((value, index) => (
          <span key={index}>{value}</span>
        ))}
    </>
  )
}
