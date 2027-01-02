import { Bookmark, BookmarkCheck, Check } from 'lucide-react'
import type { Api } from './api'
import { CatalogCover } from './CatalogCover'
import { StreamingBadges } from './StreamingBadges'
import { CoverPreview } from './TrailerButton'
import { RequestBadge, StatusAction, StatusBadge } from './LibraryStatus'
import { isUpcoming, statusText, type Entry } from './requestState'
import './poster-tile.css'

type Props = {
  request: Api
  section: 'movies' | 'tvshows'
  id: string
  title: string
  year?: number | null
  poster?: string | null
  library?: boolean
  saved?: boolean
  save?: () => void
  busy?: boolean
  status?: Entry
  add?: () => void
  adding?: boolean
  verb?: 'Add' | 'Request'
  open: () => void
}

export function PosterTile({
  request,
  section,
  id,
  title,
  year,
  poster,
  library,
  saved,
  save,
  busy,
  status,
  add,
  adding,
  verb,
  open,
}: Props) {
  const label = [
    title,
    year,
    statusText(status) ?? (library ? 'In library' : saved ? 'Saved' : null),
  ]
    .filter(Boolean)
    .join(' · ')
  return (
    <div className="poster-tile">
      <button className="poster-open" aria-label={label} aria-haspopup="dialog" onClick={open}>
        <CatalogCover section={section} src={poster} />
        <span className="poster-info">
          <StreamingBadges
            request={request}
            kind={section === 'movies' ? 'movie' : 'tv'}
            id={id}
            title={title}
          />
          <span className="poster-caption">
            <strong>{title}</strong>
            {year && <small>{year}</small>}
          </span>
        </span>
      </button>
      <CoverPreview request={request} section={section} id={id} title={title} openDetails={open} />
      {status ? (
        <>
          <StatusBadge entry={status} link={{ section, title }} />
          {isUpcoming(status) && <RequestBadge entry={status} />}
        </>
      ) : library || saved ? (
        <span className="poster-status" title={library ? 'In library' : 'Saved'}>
          {library ? <Check /> : <BookmarkCheck />}
        </span>
      ) : (
        save && (
          <button
            className="poster-save"
            disabled={busy}
            aria-label={'Save ' + title}
            title="Save to watchlist"
            onClick={save}
          >
            <Bookmark />
          </button>
        )
      )}
      {!status && !library && add && (
        <StatusAction section={section} title={title} add={add} busy={adding} verb={verb} compact />
      )}
    </div>
  )
}
