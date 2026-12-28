// Decides before direct play whether this browser can decode a video file.
// The server reports the container and RFC 6381 codec names from /info.

export type StreamInfo = { container?: string; codecs?: string[] | null }
type Probe = {
  canPlayType: (type: string) => string
  isTypeSupported?: (type: string) => boolean
}

// Chromium and Firefox demux Matroska with their WebM reader but answer "" for
// its MIME type, so ask about the codecs in containers they do name.
const matroska = ['video/mp4', 'video/webm']

/** false: the browser cannot decode it. undefined: unknown, try direct play. */
export function decodable(info: StreamInfo, probe: Probe): boolean | undefined {
  const container = info.container
  if (!container?.startsWith('video/')) return
  const named = probe.canPlayType(container) !== ''
  const candidates = named
    ? [container]
    : container === 'video/x-matroska'
      ? matroska
      : // AVI, WMV, FLV, MPEG-TS and similar have no browser demuxer.
        []
  if (!candidates.length) return false
  const codecs = info.codecs?.filter((c) => /^[\w.-]+$/.test(c))
  if (!codecs?.length) return
  return candidates.some((type) => {
    const full = `${type}; codecs="${codecs.join(', ')}"`
    return probe.canPlayType(full) !== '' || !!probe.isTypeSupported?.(full)
  })
}

export function browserProbe(element: HTMLMediaElement): Probe {
  const source = typeof MediaSource === 'undefined' ? undefined : MediaSource
  return {
    canPlayType: (type) => element.canPlayType(type),
    isTypeSupported: source && ((type) => source.isTypeSupported(type)),
  }
}
