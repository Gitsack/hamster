import { useState } from 'react'
import { ArrowDownToLine, Download, Search } from 'lucide-react'
import { ReleaseDialog } from './ReleaseDialog'
import { CoverPreview } from './TrailerButton'
import type { Context } from './Tools'
import type { LibraryItem, Section } from './types'
import './cover-action.css'

export function CoverAction({
  item,
  section,
  context,
  transferId,
  open,
}: {
  item: LibraryItem
  section: Section
  context: Context
  transferId?: string
  open: () => void
}) {
  const [releases, setReleases] = useState(false)
  const { request, user, writable } = context
  if (transferId && !releases)
    return (
      <a
        className="library-shortcut"
        href={'#/tools/activity?download=' + encodeURIComponent(transferId)}
        title="View transfer"
        aria-label={'View transfer for ' + item.title}
      >
        <ArrowDownToLine />
      </a>
    )

  if (section === 'artists' || section === 'authors') return null
  if (section === 'books' && item.file?.id)
    return (
      <a
        className="library-shortcut"
        href={'/api/v1/files/books/' + encodeURIComponent(item.file.id) + '/download'}
        download
        title="Download original"
        aria-label={'Download ' + item.title}
      >
        <Download />
      </a>
    )

  if (user.isAdmin && (!item.hasFile || item.partial))
    return (
      <>
        <button
          className="library-shortcut"
          title="Find releases"
          aria-label={'Find releases for ' + item.title}
          aria-haspopup="dialog"
          onClick={() => setReleases(true)}
        >
          <Search />
        </button>
        {releases && (
          <ReleaseDialog
            request={request}
            writable={writable}
            initialQuery={[item.creator?.title, item.title, item.year].filter(Boolean).join(' ')}
            target={{ section, id: item.id }}
            close={() => setReleases(false)}
          />
        )}
      </>
    )

  if (item.tmdbId && (section === 'movies' || section === 'tvshows'))
    return (
      <CoverPreview
        request={request}
        section={section}
        id={String(item.tmdbId)}
        title={item.title}
        openDetails={open}
      />
    )
  return null
}
