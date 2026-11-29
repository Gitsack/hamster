/**
 * The ways a show's title is written in release names, lowercased with only
 * letters and digits left.
 *
 * Releases often shorten a subtitled franchise title to the subtitle's initials:
 * "Star Trek: The Next Generation" ships as "Star Trek TNG". Matching only the
 * full title missed those episodes, and the folder then fell through to the
 * movie "Star Trek", whose title it does contain.
 */
export function showTitleVariants(title: string): string[] {
  const squash = (value: string) => value.toLowerCase().replace(/[^a-z0-9]/g, '')
  const variants = [squash(title)]

  const colon = title.indexOf(':')
  if (colon > 0) {
    const words = title
      .slice(colon + 1)
      .split(/[^A-Za-z0-9]+/)
      .filter(Boolean)
    // A single initial ("Star Trek: Voyager" -> "startrekv") is too short to
    // tell anything apart.
    if (words.length >= 2) {
      const initials = words.map((word) => word[0]).join('')
      variants.push(squash(title.slice(0, colon)) + squash(initials))
    }
  }

  return variants
}
