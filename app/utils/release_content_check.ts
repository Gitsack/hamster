/**
 * Does a downloaded file contain what its release name says?
 *
 * ffprobe only proves a file is playable, not that it is the right film. A
 * release posted as "Title.2005.1080p...H.264-GROUP" that holds a 2160p HEVC
 * encode of something else entirely passes every integrity check. The release
 * name makes concrete claims about resolution and codec, and TMDB knows the
 * runtime: a file that contradicts them is rejected, which blacklists the
 * release and lets the next search pick another one.
 */

export interface ContentFacts {
  width: number | null
  height: number | null
  videoCodec: string | null
  /** Seconds, from ffprobe */
  durationSec: number
}

type Tier = 2160 | 1080 | 720

/** Resolution the release name claims, if it names one we can check. */
export function claimedTier(releaseTitle: string): Tier | null {
  const t = releaseTitle.toLowerCase()
  const bounded = (token: string) => new RegExp(`(?:^|[^a-z0-9])${token}(?=$|[^a-z0-9])`).test(t)
  if (bounded('2160p')) return 2160
  if (bounded('1080p') || bounded('1080i')) return 1080
  if (bounded('720p')) return 720
  // Only when no explicit resolution is named: "4K.Remastered.1080p" and
  // "UHD.BluRay.1080p" are 1080p releases of 4K sources
  if (bounded('4k') || bounded('uhd')) return 2160
  return null
}

/**
 * Tier the file actually is. Width decides for cropped scope films (1920x800 is
 * still 1080p); height decides for narrow ones (1440x1080 is still 1080p).
 */
export function actualTier(width: number | null, height: number | null): Tier | 'sd' | null {
  if (!width || !height) return null
  if (width >= 3200 || height >= 1800) return 2160
  if (width >= 1700 || height >= 1000) return 1080
  if (width >= 1200 || height >= 700) return 720
  return 'sd'
}

type CodecFamily = 'h264' | 'hevc'

/** Codec family the release name claims. "H 264" and "H.264" both count. */
export function claimedCodec(releaseTitle: string): CodecFamily | null {
  const t = releaseTitle.toLowerCase()
  const hevc = /(?:^|[^a-z0-9])(?:[xh][ ._]?265|hevc)(?=$|[^a-z0-9])/.test(t)
  const h264 = /(?:^|[^a-z0-9])(?:[xh][ ._]?264|avc)(?=$|[^a-z0-9])/.test(t)
  // A name that claims both says nothing checkable
  if (hevc === h264) return null
  return hevc ? 'hevc' : 'h264'
}

function actualCodec(videoCodec: string | null): CodecFamily | null {
  const c = videoCodec?.toLowerCase()
  if (c === 'h264') return 'h264'
  if (c === 'hevc' || c === 'h265') return 'hevc'
  return null
}

/**
 * Runtime tolerance. Generous on purpose: extended and director's cuts run
 * well past TMDB's theatrical runtime, and a few films list credits-less
 * runtimes. What this catches is an episode, a sample or a different-length
 * film, not a cut.
 */
const MIN_RUNTIME_RATIO = 0.6
const MAX_RUNTIME_RATIO = 1.6

/**
 * Returns why the file does not match its release (or the movie), or null when
 * nothing contradicts it. Claims the release name does not make are not checked.
 */
export function findContentMismatch(
  releaseTitle: string,
  facts: ContentFacts,
  expectedRuntimeMin?: number | null
): string | null {
  const problems: string[] = []

  const claimed = claimedTier(releaseTitle)
  const actual = actualTier(facts.width, facts.height)
  if (claimed && actual && claimed !== actual) {
    problems.push(
      `release says ${claimed}p but the video is ${facts.width}x${facts.height} (${actual === 'sd' ? 'SD' : `${actual}p`})`
    )
  }

  const claimedC = claimedCodec(releaseTitle)
  const actualC = actualCodec(facts.videoCodec)
  if (claimedC && actualC && claimedC !== actualC) {
    problems.push(
      `release says ${claimedC.toUpperCase()} but the video is ${actualC.toUpperCase()}`
    )
  }

  if (expectedRuntimeMin && expectedRuntimeMin >= 40 && facts.durationSec > 0) {
    const minutes = facts.durationSec / 60
    const ratio = minutes / expectedRuntimeMin
    if (ratio < MIN_RUNTIME_RATIO || ratio > MAX_RUNTIME_RATIO) {
      problems.push(
        `file runs ${Math.round(minutes)} min but the movie runs ${expectedRuntimeMin} min`
      )
    }
  }

  if (problems.length === 0) return null
  return `Import rejected: file does not match the release — ${problems.join('; ')}. Likely a mislabeled or fake release.`
}
