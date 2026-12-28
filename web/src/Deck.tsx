import { useEffect, useRef, useState, type PointerEvent } from 'react'
import {
  Play,
  Plus,
  X,
  Sparkles,
  UserRound,
  Bookmark,
  Film,
  BookOpen,
  Disc3,
  Tv,
  Star,
} from 'lucide-react'
import type { Api } from './api'
import { useVideoDetails } from './Related'
import { Trailer } from './Trailer'
import './deck.css'
import { artworkBox, artworkUrl } from './artwork'

export const types = { movie: 'Movie', tv: 'TV show', book: 'Book', album: 'Album' }
export type Kind = keyof typeof types
export type Card = {
  key: string
  mediaType: Kind
  externalId: string
  title: string | null
  backdropUrl?: string | null
  posterUrl: string | null
  year: number | null
  genres: string[]
  subtitle?: string
  overview?: string
  reason?: string
  rating?: number
  isNew?: boolean
  saved?: boolean
  inLibrary?: boolean
}
export type Decision = 'request' | 'skip' | 'save'
type Props = {
  card: Card
  next?: Card
  remaining: number
  busy: boolean
  decide: (choice: Decision) => Promise<void>
  request: Api
  admin: boolean
}

const icons = { movie: Film, tv: Tv, book: BookOpen, album: Disc3 }

function Cover({ card }: { card: Card }) {
  const [failed, setFailed] = useState(false)
  const Icon = icons[card.mediaType]
  const src = artworkUrl(card.posterUrl, 'poster')
  const box = card.mediaType === 'album' ? artworkBox.square : artworkBox.poster
  return src && !failed ? (
    <img
      src={src}
      width={box.width}
      height={box.height}
      decoding="async"
      alt=""
      draggable={false}
      referrerPolicy="no-referrer"
      onLoad={(e) => {
        if (e.currentTarget.naturalWidth <= 2) setFailed(true)
      }}
      onError={() => setFailed(true)}
    />
  ) : (
    <Icon />
  )
}

export function StartStage({ cards, start }: { cards: Card[]; start: () => void }) {
  const fan = cards.slice(0, 3)
  const mix = [...new Set(cards.map((card) => card.mediaType))].map(
    (kind) => ({ movie: 'movies', tv: 'TV', album: 'music', book: 'books' })[kind]
  )
  const label = new Intl.ListFormat('en').format(mix)
  return (
    <div className="match-intro">
      <div className="match-fan" aria-hidden>
        {fan.map((card, i) => {
          const offset = i === 0 ? 0 : i === 1 ? -1 : 1
          return (
            <div
              key={card.key}
              className="deck-art"
              style={{
                transform: 'translateX(' + offset * 38 + '%) rotate(' + offset * 10 + 'deg)',
                zIndex: i === 0 ? 2 : 1,
              }}
            >
              <Cover card={card} />
            </div>
          )
        })}
      </div>
      <div className="match-invite">
        <h3>
          {cards.length} {cards.length === 1 ? 'pick' : 'picks'} ready
        </h3>
        <p>{label.charAt(0).toUpperCase() + label.slice(1)}, one at a time.</p>
        <button className="primary" onClick={start}>
          <Play />
          Start matching
        </button>
        <small>
          <kbd>←</kbd> Skip <kbd>↑</kbd> Save <kbd>→</kbd> Request
        </small>
      </div>
    </div>
  )
}

export function Deck({ card, next, busy, decide, request, admin, remaining }: Props) {
  const panel = useRef<HTMLElement>(null)
  const drag = useRef<{
    id: number
    x: number
    y: number
    dx: number
    active: boolean
    threshold: number
  } | null>(null)
  const [offset, setOffset] = useState(0)
  const [leaving, setLeaving] = useState<Decision>()
  const [opened, setOpened] = useState(false)
  const [expanded, setExpanded] = useState(false)
  const Icon = icons[card.mediaType]
  const video = ['movie', 'tv'].includes(card.mediaType) && /^[1-9]\d*$/.test(card.externalId)
  const { extras, links } = useVideoDetails(
    { request, kind: card.mediaType, id: card.externalId, title: card.title },
    video
  )
  // Warm the next lookup without creating a second YouTube player.
  useVideoDetails(
    { request, kind: next?.mediaType ?? '', id: next?.externalId ?? '', title: next?.title },
    !!next && ['movie', 'tv'].includes(next.mediaType) && /^[1-9]\d*$/.test(next.externalId)
  )
  const cast = extras.data?.cast ?? []
  const armed = drag.current && Math.abs(offset) >= drag.current.threshold
  const stamp =
    leaving || (Math.abs(offset) > 14 ? (offset > 0 ? 'request' : opened ? 'save' : 'skip') : null)
  const locked = busy || !!leaving
  const reduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches

  useEffect(() => {
    const panelTop = panel.current?.getBoundingClientRect().top
    if (panelTop && panelTop > innerHeight * 0.19)
      panel.current?.closest('.rec-view')?.scrollIntoView({ block: 'start' })
  }, [])

  useEffect(() => {
    // Safari can take over a curved gesture for page scrolling mid-swipe.
    // Keep ordinary vertical scrolling until the user actually drags sideways.
    const element = panel.current
    function retainSwipe(event: TouchEvent) {
      if (drag.current?.active && event.cancelable) event.preventDefault()
    }
    element?.addEventListener('touchmove', retainSwipe, { passive: false })
    return () => element?.removeEventListener('touchmove', retainSwipe)
  }, [])

  const committing = useRef(false)
  function commit(choice: Decision) {
    if (locked || committing.current || drag.current) return
    committing.current = true
    const action = opened && choice === 'skip' ? 'save' : choice
    setLeaving(action)
    // Keep the current card mounted while the verdict animates. A failed
    // request returns it to the stack instead of losing the recommendation.
    const delay = reduced ? 0 : 210
    window.setTimeout(async () => {
      try {
        await decide(action)
      } finally {
        committing.current = false
        setLeaving(undefined)
      }
    }, delay)
  }

  useEffect(() => {
    function key(e: KeyboardEvent) {
      if (
        locked ||
        e.defaultPrevented ||
        e.repeat ||
        e.altKey ||
        e.ctrlKey ||
        e.metaKey ||
        e.shiftKey ||
        document.querySelector('dialog[open]') ||
        drag.current ||
        (e.target instanceof Element &&
          e.target.closest('input,textarea,select,a,button,[contenteditable]'))
      )
        return
      const rect = panel.current?.getBoundingClientRect()
      if (!rect || rect.bottom < 100 || rect.top > innerHeight - 100) return
      const action = { ArrowLeft: 'skip', ArrowUp: 'save', ArrowRight: 'request' } as const
      if (Object.hasOwn(action, e.key)) {
        e.preventDefault()
        commit(action[e.key as keyof typeof action])
      }
    }
    window.addEventListener('keydown', key)
    return () => window.removeEventListener('keydown', key)
  })
  function start(e: PointerEvent<HTMLElement>) {
    if (
      locked ||
      !e.isPrimary ||
      e.button !== 0 ||
      drag.current ||
      (e.target as Element).closest('a,button,[data-control]')
    )
      return
    e.currentTarget.setPointerCapture(e.pointerId)
    drag.current = {
      id: e.pointerId,
      x: e.clientX,
      y: e.clientY,
      dx: 0,
      active: false,
      threshold: Math.min(140, e.currentTarget.clientWidth * 0.3),
    }
  }
  function move(e: PointerEvent<HTMLElement>) {
    const d = drag.current
    if (!d || d.id !== e.pointerId) return
    const dx = e.clientX - d.x
    if (!d.active) {
      if (Math.abs(dx) < 10 || Math.abs(dx) <= Math.abs(e.clientY - d.y)) return
      d.active = true
    }
    d.dx = dx
    setOffset(dx)
  }
  function finish(e: PointerEvent<HTMLElement>) {
    const d = drag.current
    if (!d || d.id !== e.pointerId) return
    drag.current = null
    setOffset(0)
    // Commit exactly what the stamp showed. Cancellation and lost capture
    // can report bogus coordinates and must never trigger a request.
    if (e.type === 'pointerup' && d.active && Math.abs(d.dx) >= d.threshold)
      commit(d.dx > 0 ? 'request' : 'skip')
  }
  const actionLabel = { request: 'Request', skip: 'Skip', save: 'Save' }
  const stampLabel = { request: 'Requesting', skip: 'Skipping', save: 'Saving' }
  const StampIcon = stamp && { request: Plus, skip: X, save: Bookmark }[stamp]
  return (
    <section
      className="swipe-deck"
      ref={panel}
      aria-label="Swipe recommendations"
      aria-busy={locked}
    >
      <div className="deck-stage" data-stack={remaining > 1}>
        <article
          className="deck-card"
          aria-roledescription="recommendation"
          aria-label={card.title ?? undefined}
          data-dragging={!!offset && !leaving}
          data-kind={card.mediaType}
          data-leaving={leaving}
          style={
            !leaving
              ? {
                  transform:
                    'translateX(' +
                    offset +
                    'px) rotate(' +
                    Math.max(-6, Math.min(6, offset / 34)) +
                    'deg)',
                }
              : undefined
          }
          onPointerDown={start}
          onPointerMove={move}
          onPointerUp={finish}
          onPointerCancel={finish}
          onLostPointerCapture={finish}
          onDragStart={(e) => e.preventDefault()}
        >
          {video && (
            <Trailer
              card={card.backdropUrl ? card : { ...card, backdropUrl: extras.data?.backdropUrl }}
              videoKey={extras.data?.key}
            />
          )}
          <div className="match-body">
            <div className="deck-art">
              <Cover card={card} />
              {!!links.data?.links.length && (
                <div className="match-offers">
                  {links.data.links.map((link) => (
                    <a
                      target="_blank"
                      rel="noreferrer"
                      key={link.name}
                      href={link.url}
                      title={link.name + ' · ' + link.offer}
                      aria-label={'Watch on ' + link.name}
                      onClick={() => setOpened(true)}
                    >
                      {artworkUrl(link.logoUrl, 'thumb') ? (
                        <img
                          alt={link.name}
                          src={artworkUrl(link.logoUrl, 'thumb')}
                          width={artworkBox.logo.width}
                          height={artworkBox.logo.height}
                          loading="lazy"
                          decoding="async"
                          referrerPolicy="no-referrer"
                          draggable={false}
                        />
                      ) : (
                        link.name
                      )}
                    </a>
                  ))}
                </div>
              )}
            </div>
            <div className="deck-copy">
              <div className="deck-meta">
                <Icon />
                {[types[card.mediaType], card.year, card.isNew && 'New']
                  .filter(Boolean)
                  .join(' · ')}
                {Number(card.rating) > 0 && (
                  <span>
                    <Star />
                    {Number(card.rating).toFixed(1)}
                  </span>
                )}
              </div>
              <h3 aria-live="polite">{card.title || 'Untitled'}</h3>
              {card.subtitle && <p>{card.subtitle}</p>}
              {card.reason && (
                <div className="match-reason">
                  <Sparkles />
                  {card.reason}
                </div>
              )}
              {!!card.genres?.length && (
                <ul aria-label="Genres" className="match-genres">
                  {card.genres.slice(0, 4).map((genre) => (
                    <li key={genre}>{genre}</li>
                  ))}
                </ul>
              )}
            </div>
            {card.overview && (
              <p className="match-overview" data-expanded={expanded}>
                {card.overview}
              </p>
            )}
            {card.overview && card.overview.length > 150 && (
              <button
                className="match-more"
                aria-expanded={expanded}
                onClick={() => setExpanded(!expanded)}
              >
                {expanded ? 'Show less' : 'Full synopsis'}
              </button>
            )}
          </div>
          {!!cast.length && (
            <ul className="match-cast" data-control aria-label="Cast">
              {cast.map((person, i) => (
                <li key={i}>
                  {artworkUrl(person.photo, 'thumb') ? (
                    <img
                      alt=""
                      src={artworkUrl(person.photo, 'thumb')}
                      width={artworkBox.square.width}
                      height={artworkBox.square.height}
                      loading="lazy"
                      decoding="async"
                      referrerPolicy="no-referrer"
                      draggable={false}
                    />
                  ) : (
                    <UserRound />
                  )}
                  <span>
                    <strong>
                      {person.id ? (
                        <a
                          href={
                            '#/tools/discover/' +
                            (card.mediaType === 'movie' ? 'movies' : 'tvshows') +
                            '?lane=person&id=' +
                            person.id
                          }
                        >
                          {person.name}
                        </a>
                      ) : (
                        person.name
                      )}
                    </strong>
                    <small>{person.character}</small>
                  </span>
                </li>
              ))}
            </ul>
          )}
          {stamp && <div className="match-wash" data-action={stamp} />}
        </article>
        {stamp && StampIcon && (
          <div
            aria-hidden
            className="deck-stamp"
            data-action={stamp}
            data-armed={!!armed || !!leaving}
          >
            <StampIcon />
            {leaving ? stampLabel[stamp] : armed ? 'Release to ' + stamp : actionLabel[stamp]}
          </div>
        )}
      </div>
      <div className="deck-buttons">
        <button disabled={locked} onClick={() => commit('skip')} aria-keyshortcuts="ArrowLeft">
          <X />
          Skip<kbd>←</kbd>
        </button>
        <button disabled={locked} onClick={() => commit('save')} aria-keyshortcuts="ArrowUp">
          <Bookmark />
          Save<kbd>↑</kbd>
        </button>
        <button
          disabled={locked}
          onClick={() => commit('request')}
          className="primary"
          aria-keyshortcuts="ArrowRight"
        >
          <Plus />
          Request<kbd>→</kbd>
        </button>
        <span>{remaining} left</span>
      </div>
      <div className="deck-help">
        <small>
          {extras.isError ? 'Trailer and cast unavailable. ' : ''}
          {opened
            ? 'Skipping now saves this title because you opened a streaming link.'
            : admin
              ? card.mediaType === 'tv'
                ? 'Request adds season 1 to your library.'
                : 'Request adds this title to your library.'
              : 'Requests go to an administrator for review.'}
        </small>
        {video && (
          <a
            target="_blank"
            rel="noreferrer"
            href={'https://www.themoviedb.org/' + card.mediaType + '/' + card.externalId}
          >
            TMDB ↗
          </a>
        )}
      </div>
    </section>
  )
}
