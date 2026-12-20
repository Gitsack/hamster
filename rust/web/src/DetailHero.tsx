import { useState, type ReactNode } from 'react'
import { Play, Star, X, UserRound } from 'lucide-react'
import type { Api } from './api'
import type { Section } from './types'
import { DetailStrip } from './DetailStrip'
import { CatalogCover } from './CatalogCover'
import { StreamingBadges } from './StreamingBadges'
import { useExtras } from './Related'

type HeroProps = {
  section: Section
  title: string
  image?: string | null
  year?: number | null
  runtime?: number | null
  progress?: string
  status?: ReactNode
  genres?: string[]
  rating?: number | null
  subtitle?: ReactNode
  overview?: string | null
  tmdbId?: string | number | null
  request?: Api
  children?: ReactNode
  contents?: ReactNode
}

function count(n: number | undefined, unit: string) {
  return n ? n + ' ' + unit + (n === 1 ? '' : 's') : ''
}

export function DetailHero({
  section,
  title,
  image,
  subtitle,
  year,
  status,
  tmdbId,
  request,
  children,
  ...info
}: HeroProps) {
  const [playing, setPlaying] = useState(false)
  const kind = section === 'movies' ? 'movie' : section === 'tvshows' ? 'tv' : ''
  const id = kind && /^[1-9]\d{0,8}$/.test(String(tmdbId)) ? String(tmdbId) : ''
  const { data } = useExtras(request, kind, id)
  const duration = info.runtime || data?.runtime
  const runtime = duration
    ? [duration >= 60 && Math.floor(duration / 60) + 'h', duration % 60 && (duration % 60) + 'm']
        .filter(Boolean)
        .join(' ')
    : ''
  const meta = [
    year,
    runtime && (kind === 'tv' ? runtime + ' per episode' : runtime),
    info.progress ||
      [count(data?.seasons, 'season'), count(data?.episodes, 'episode')]
        .filter(Boolean)
        .join(' · '),
  ]
    .filter(Boolean)
    .join(' · ')
  const rating = Number(info.rating || data?.rating)
  const overview = info.overview || data?.overview
  const genres = info.genres?.length ? info.genres : data?.genres
  const trailer = data?.key && /^[a-zA-Z0-9_-]{6,32}$/.test(data.key) ? data.key : undefined
  return (
    <>
      <div className="feature">
        <CatalogCover section={section} src={image} />
        <div className="feature-copy">
          <h3>{title}</h3>
          {typeof subtitle === 'string' ? <p>{subtitle}</p> : subtitle}
          {meta && <p className="meta">{meta}</p>}
          {(rating > 0 || status) && (
            <div className="feature-status">
              {rating > 0 && (
                <span className="rating">
                  <Star />
                  {rating.toFixed(1)} / 10
                </span>
              )}
              {status}
            </div>
          )}
          {!!genres?.length && (
            <ul aria-label="Genres" className="feature-genres">
              {genres.map((genre) => (
                <li key={genre}>{genre}</li>
              ))}
            </ul>
          )}
          {trailer && (
            <button
              className="detail-trailer-button"
              aria-expanded={playing}
              onClick={() => setPlaying(!playing)}
            >
              {playing ? (
                <>
                  <X />
                  Close trailer
                </>
              ) : (
                <>
                  <Play />
                  Play trailer
                </>
              )}
            </button>
          )}
        </div>
      </div>
      {playing && trailer && (
        <div className="detail-trailer">
          <iframe
            title={title + ' trailer'}
            src={
              'https://www.youtube-nocookie.com/embed/' +
              trailer +
              '?autoplay=1&playsinline=1&rel=0'
            }
            allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
            allowFullScreen
            referrerPolicy="strict-origin-when-cross-origin"
          />
          <a target="_blank" rel="noreferrer" href={'https://www.youtube.com/watch?v=' + trailer}>
            Watch on YouTube ↗
          </a>
        </div>
      )}
      {children}
      {request && id && (
        <StreamingBadges request={request} kind={kind} id={id} title={title} detailed />
      )}
      {overview && <p className="synopsis">{overview}</p>}
      {info.contents}
      {!!data?.cast?.length && (
        <DetailStrip title="Cast" variant="cast">
          {data.cast.map((person, index) => (
            <li key={index}>
              <span>
                <UserRound />
                {person.photo && (
                  <img
                    alt=""
                    src={person.photo}
                    loading="lazy"
                    referrerPolicy="no-referrer"
                    onError={(e) => (e.currentTarget.hidden = true)}
                  />
                )}
              </span>
              <strong>{person.name}</strong>
              <small>{person.character}</small>
            </li>
          ))}
        </DetailStrip>
      )}
    </>
  )
}
