const quality = /\b(2160p|1080p|720p|480p|4k|uhd|blu-?ray|bdrip|web(-?dl|-?rip)?|hdtv|dvd(rip)?|remux|x26[45]|h26[45]|hevc|flac|mp3|320|epub|retail)\b.*$/i

function clean(text: string) {
  return text
    .replace(/[._]+/g, ' ')
    .replace(/[[({][^\])}]*[\])}]/g, ' ')
    .replace(/\s+/g, ' ')
    .replace(/^[\s-]+|[\s-]+$/g, '')
}

/** A first search term for a file whose title is not in the library: what stands before the year. */
export function fileTitle(path: string, kind: string) {
  const parts = path.split('/').filter(Boolean)
  const file = (parts.pop() ?? '').replace(/\.[a-z0-9]{2,4}$/i, '')
  const folder = parts.at(-1)
  // An album is named by its folder, a movie by whichever carries the year.
  const dated = /^(.+?)[\s._([-]+((?:19|20)\d{2})(?!\d)/
  const name =
    kind === 'track'
      ? (folder ?? file)
      : kind === 'movie' && !dated.test(file) && folder && dated.test(folder)
        ? folder
        : file
  const before = kind === 'book' ? undefined : dated.exec(name)?.[1]
  return clean(before ?? name.replace(quality, '')) || clean(name) || name
}
