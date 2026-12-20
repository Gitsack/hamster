import { useState } from 'react'
import { BookOpen, Disc3, Film, Tv, UserRound } from 'lucide-react'
import './catalog-cover.css'

const icons = {
  movies: Film,
  tvshows: Tv,
  albums: Disc3,
  books: BookOpen,
  artists: UserRound,
  authors: UserRound,
}

export function CatalogCover({
  section,
  src,
}: {
  section: keyof typeof icons
  src?: string | null
}) {
  const [failed, setFailed] = useState('')
  const Icon = icons[section]
  return (
    <span className="catalog-cover" data-section={section} aria-hidden="true">
      {src &&
      failed !== src &&
      (/^https?:\/\//i.test(src) || src.startsWith('/api/v1/playback/artwork/')) ? (
        <img
          alt=""
          src={src}
          loading="lazy"
          decoding="async"
          referrerPolicy="no-referrer"
          onLoad={(e) => {
            if (e.currentTarget.naturalWidth <= 2) setFailed(src)
          }}
          onError={() => setFailed(src)}
        />
      ) : (
        <Icon />
      )}
    </span>
  )
}
