import { useState, type ReactNode } from 'react'
import { TrailerButton } from './TrailerButton'
import { Star, UserRound } from 'lucide-react'
import type { Api } from './api'
import type { Section } from './types'
import { DetailStrip } from './DetailStrip'
import { CatalogCover } from './CatalogCover'
import { StreamingBadges } from './StreamingBadges'
import { useExtras } from './useExtras'
import { artworkBox, artworkUrl } from './artwork'

type HeroProps = {
  section: Section
  libraryShow?: boolean
  art?: Section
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
  controls?: (trailer: ReactNode) => ReactNode
  children?: ReactNode
  contents?: ReactNode
  notice?: ReactNode
}

function count(n: number | undefined, unit: string) {
  return n ? n + ' ' + unit + (n === 1 ? '' : 's') : ''
}

export function DetailHero({
  section,
  libraryShow,
  art = section,
  title,
  image,
  subtitle,
  year,
  status,
  tmdbId,
  request,
  controls,
  children,
  ...info
}: HeroProps) {
  const kind = section === 'movies' ? 'movie' : section === 'tvshows' ? 'tv' : ''
  const id = kind && /^[1-9]\d{0,8}$/.test(String(tmdbId)) ? String(tmdbId) : ''
  const { data } = useExtras(request, kind, id)
  const explore = (lane: string, ref: string | number) =>
    '#/tools/discover/' + section + '?lane=' + lane + '&id=' + ref
  const duration = info.runtime || data?.runtime
  const runtime = duration
    ? [duration >= 60 && Math.floor(duration / 60) + 'h', duration % 60 && (duration % 60) + 'm']
        .filter(Boolean)
        .join(' ')
    : ''
  const network = libraryShow && typeof subtitle === 'string' ? subtitle : ''
  const meta = [
    network,
    year,
    runtime && (kind === 'tv' ? runtime + ' per episode' : runtime),
    info.progress ||
      [count(data?.seasons, 'season'), count(data?.episodes, 'episode')]
        .filter(Boolean)
        .join(' · '),
  ]
    .filter(Boolean)
    .join(' · ')
  const [expanded, setExpanded] = useState(false)
  const rating = Number(info.rating || data?.rating)
  const overview = info.overview || data?.overview
  const genres = info.genres?.length ? info.genres : data?.genres
  const trailerButton = <TrailerButton videoKey={data?.key} title={title} />
  return (
    <>
      <div className={libraryShow ? 'feature show-intro' : 'feature'}>
        <CatalogCover section={art} src={image} size="poster" eager />
        <div className="feature-copy">
          <h3>{title}</h3>
          {!network && (typeof subtitle === 'string' ? <p>{subtitle}</p> : subtitle)}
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
          {libraryShow && overview && (
            <p className="synopsis">
              {expanded || overview.length <= 180
                ? overview
                : overview.slice(0, 175).replace(/\s+\S*$/, '') + '…'}
              {overview.length > 180 && (
                <button aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
                  {expanded ? 'Show less' : 'Read more'}
                </button>
              )}
            </p>
          )}
          <div className="detail-controls">
            {controls ? (
              controls(trailerButton)
            ) : (
              <>
                {children}
                {trailerButton}
              </>
            )}
          </div>
        </div>
      </div>
      {info.notice}
      {request && id && (
        <StreamingBadges request={request} kind={kind} id={id} title={title} detailed />
      )}
      {!libraryShow && overview && <p className="synopsis">{overview}</p>}
      {data && id && (
        <div className="credit-links">
          {!!data.directors?.length && (
            <span>
              {kind === 'movie' ? 'Directed by' : 'Created by'}{' '}
              {data.directors.map((d, i) => (
                <a key={d.id} href={explore('person', d.id)}>
                  {i ? ', ' : ''}
                  {d.name}
                </a>
              ))}
            </span>
          )}
          {data.collection?.id && (
            <a href={explore('collection', data.collection.id)}>
              {data.collection.name || 'View collection'}
            </a>
          )}
          <a href={explore('similar', id)}>More like this</a>
        </div>
      )}
      {info.contents}
      {!!data?.cast?.length && (
        <DetailStrip title="Cast" variant="cast">
          {data.cast.map((person, index) => (
            <li key={index}>
              <span>
                <UserRound />
                {artworkUrl(person.photo, 'thumb') && (
                  <img
                    alt=""
                    src={artworkUrl(person.photo, 'thumb')}
                    width={artworkBox.square.width}
                    height={artworkBox.square.height}
                    loading="lazy"
                    decoding="async"
                    referrerPolicy="no-referrer"
                    onError={(e) => (e.currentTarget.hidden = true)}
                  />
                )}
              </span>
              <strong>
                {person.id ? <a href={explore('person', person.id)}>{person.name}</a> : person.name}
              </strong>
              <small>{person.character}</small>
            </li>
          ))}
        </DetailStrip>
      )}
    </>
  )
}
