import { useState } from 'react'
import { Activity, Download, Search } from 'lucide-react'
import { ReleaseDialog } from './ReleaseDialog'
import { CoverPreview } from './TrailerButton'
import { releaseQuery } from './kinds'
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
        <Activity />
      </a>
    )

  if (section === 'artists' || section === 'authors') return null
  // An audiobook can have many files. Its page lists them.
  if (item.kind === 'audiobook' && item.hasFile) return null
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

  // Nothing to find yet. The details page still offers a search under More actions.
  if (user.isAdmin && !item.upcoming && (!item.hasFile || item.partial))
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
            initialQuery={releaseQuery(item)}
            image={item.posterUrl}
            hasFile={item.hasFile}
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
