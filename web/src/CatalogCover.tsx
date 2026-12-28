import { useState } from 'react'
import { BookOpen, Disc3, Film, Tv, UserRound } from 'lucide-react'
import { artworkBox, artworkUrl, type ArtworkSize } from './artwork'
import './catalog-cover.css'

const icons = {
  movies: Film,
  tvshows: Tv,
  albums: Disc3,
  books: BookOpen,
  artists: UserRound,
  authors: UserRound,
}

const square = new Set(['albums', 'artists', 'authors'])

export function CatalogCover({
  section,
  src,
  size = 'thumb',
  eager = false,
}: {
  section: keyof typeof icons
  src?: string | null
  size?: ArtworkSize
  /** Above-the-fold artwork (detail heroes) loads immediately. */
  eager?: boolean
}) {
  const [failed, setFailed] = useState('')
  const Icon = icons[section]
  const url = artworkUrl(src, size)
  const box = square.has(section) ? artworkBox.square : artworkBox.poster
  return (
    <span className="catalog-cover" data-section={section} aria-hidden="true">
      {url && failed !== url ? (
        <img
          alt=""
          src={url}
          width={box.width}
          height={box.height}
          loading={eager ? 'eager' : 'lazy'}
          fetchPriority={eager ? 'high' : undefined}
          decoding="async"
          referrerPolicy="no-referrer"
          onLoad={(e) => {
            if (e.currentTarget.naturalWidth <= 2) setFailed(url)
          }}
          onError={() => setFailed(url)}
        />
      ) : (
        <Icon />
      )}
    </span>
  )
}
