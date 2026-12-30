import type { Bitrate } from './types'

const reasons = {
  runtime: 'Unknown: the library has no runtime for this title',
  size: 'Unknown: the indexer did not report a size',
}

/** Size divided by the runtime in the library. It is an estimate, so it says so. */
export function ReleaseBitrate({ bitrate }: { bitrate?: Bitrate }) {
  if (!bitrate) return null
  if (bitrate.missing)
    return <span title={reasons[bitrate.missing]}>Bitrate unknown</span>
  return (
    <span title="Estimated from the size and the runtime in the library">
      ≈ {bitrate.mbps?.toLocaleString(undefined, { maximumFractionDigits: 1 })} Mbps
    </span>
  )
}
