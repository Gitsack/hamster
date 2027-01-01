import { useState, useEffect } from 'react'
import { useQuery } from '@tanstack/react-query'
import { CatalogCover } from './CatalogCover'
import { Heading, LibraryFilter, LibrarySort } from './LibraryControls'
import { ChevronLeft, ChevronRight } from 'lucide-react'
import type { Api } from './api'
import { asDetail } from './catalog'
import { MediaActions } from './Player'
import type { DetailRow, Section, User } from './types'
import './tracks.css'
import { useSort } from './useSort'
import { LoadFailure, useLoadFailure } from './LoadFailure'

type Props = {
  request: Api
  writable: boolean
  user: User
  open: (section: Section, id: string) => void
}
type Song = {
  coverUrl?: string | null
  title: string
  artist: string
  album: string | null
  duration: number | null
  albumId?: string
  id?: string
}
function SongRow({ song, open }: { song: Song } & Pick<Props, 'open'>) {
  const { title, artist, album, albumId, duration, id } = song
  const row: DetailRow = {
    title,
    group: artist,
    media: id
      ? { kind: 'audio', src: '/api/v1/playback/stream/' + id, duration: duration ?? undefined }
      : undefined,
    downloadUrl: id ? '/api/v1/files/tracks/' + id + '/download' : undefined,
  }
  const label = (
    <>
      <strong>{title}</strong>
      <span>{[artist, album].filter(Boolean).join(' · ')}</span>
    </>
  )
  return (
    <li>
      <CatalogCover section="albums" src={song.coverUrl} />
      {albumId ? (
        <button className="song-label" title="Open album" onClick={() => open('albums', albumId)}>
          {label}
        </button>
      ) : (
        <div className="song-label">{label}</div>
      )}
      {duration != null && (
        <small>
          {Math.floor(duration / 60)}:{String(duration % 60).padStart(2, '0')}
        </small>
      )}
      {albumId && id ? (
        <MediaActions
          item={{
            ...asDetail('albums', {
              id: albumId,
              title: album ?? '',
              artistName: artist,
              coverUrl: song.coverUrl,
            }),
            rows: [row],
          }}
          row={row}
        />
      ) : (
        <span>Not available</span>
      )}
    </li>
  )
}

const pageSize = 50
export default function Tracks({ request, user, open, writable }: Props) {
  const order = useSort('music-files', { request, user, writable })
  const [text, setText] = useState('')
  const [{ q, offset }, setPage] = useState({ q: '', offset: 0 })
  useEffect(() => {
    if (q === text.trim()) return
    const handle = setTimeout(() => setPage({ q: text.trim(), offset: 0 }), 200)
    return () => clearTimeout(handle)
  }, [text, q])
  const local = useQuery({
    queryKey: ['library', user.id, 'tracks', q, offset, order.sort],
    queryFn: ({ signal }) =>
      request<Song[]>(
        'tracks/files?' +
          new URLSearchParams({
            q,
            sort: order.sort,
            limit: String(pageSize + 1),
            offset: String(offset),
          }),
        undefined,
        signal
      ),
    networkMode: 'always',
    refetchOnReconnect: true,
  })
  const failure = useLoadFailure(
    JSON.stringify([q, offset, order.sort]),
    local.error,
    local.isFetching,
    () => void local.refetch()
  )
  return (
    <div className="library-collection">
      <div className="toolbar">
        <Heading section="tracks" />
        <LibraryFilter noun="tracks" query={text} change={setText} />
        <div className="controls">
          <LibrarySort
            noun="tracks"
            sort={order.sort}
            sortNames={order.options}
            change={(value) => {
              order.change(value)
              setPage({ q, offset: 0 })
            }}
          />
        </div>
      </div>
      <div className="song-search">
        {local.isPending && !failure && <p role="status">Finding tracks…</p>}
        {order.error && <p role="alert">{order.error}</p>}
        {failure && <LoadFailure noun="tracks" stale={!!local.data?.length} {...failure} />}
        {local.data?.length === 0 && !failure && (
          <p role="status">
            {!q ? 'No tracks yet. Import music to listen here.' : 'No matching tracks.'}
          </p>
        )}
        <ul>
          {local.data?.slice(0, pageSize).map((song) => (
            <SongRow key={song.id} song={song} open={open} />
          ))}
        </ul>
        {(offset > 0 || (local.data?.length ?? 0) > pageSize) && (
          <div>
            <button disabled={!offset} onClick={() => setPage({ q, offset: offset - pageSize })}>
              <ChevronLeft />
              Previous
            </button>
            <span>Page {offset / pageSize + 1}</span>
            <button
              disabled={(local.data?.length ?? 0) <= pageSize}
              onClick={() => setPage({ q, offset: offset + pageSize })}
            >
              Next
              <ChevronRight />
            </button>
          </div>
        )}
      </div>
    </div>
  )
}
