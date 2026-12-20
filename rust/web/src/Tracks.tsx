import { useState, useEffect } from 'react'
import { useMutation, useQuery } from '@tanstack/react-query'
import { Search, Music2, AudioLines, ChevronLeft, ChevronRight } from 'lucide-react'
import type { Api } from './api'
import { asDetail } from './catalog'
import { MediaActions } from './Player'
import type { DetailRow, Section, User } from './types'
import './tracks.css'
import { useSort } from './useSort'

type Props = {
  request: Api
  writable: boolean
  user: User
  open: (section: Section, id: string) => void
  close?: () => void
}
type Song = {
  title: string
  artist: string
  album: string | null
  duration: number | null
  albumId?: string
  id?: string
}
type Recording = {
  musicbrainzId: string
  title: string
  artistName: string
  albumTitle: string | null
  duration: number | null
  albumId?: string
  fileId?: string
}

function SongRow({ song, open, close }: { song: Song } & Pick<Props, 'open' | 'close'>) {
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
      {id ? <AudioLines aria-hidden /> : <Music2 aria-hidden />}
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
          item={{ ...asDetail('albums', { id: albumId, title: album ?? '' }), rows: [row] }}
          row={row}
          onPlay={close}
        />
      ) : (
        <span>Not available</span>
      )}
    </li>
  )
}

const pageSize = 50
export default function Tracks({ request, user, open, close, writable }: Props) {
  const order = useSort('music-files', { request, user, writable })
  const [external, setExternal] = useState(false)
  const [text, setText] = useState('')
  const [artist, setArtist] = useState('')
  const [{ q, offset }, setPage] = useState({ q: '', offset: 0 })
  useEffect(() => {
    if (external || q === text.trim()) return
    const handle = setTimeout(() => setPage({ q: text.trim(), offset: 0 }), 200)
    return () => clearTimeout(handle)
  }, [text, q, external])
  const local = useQuery({
    queryKey: ['library', user.id, 'tracks', q, offset, order.sort],
    enabled: !external,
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
  })
  const remote = useMutation({
    mutationFn: (params: URLSearchParams) => request<Recording[]>('tracks/search?' + params),
    retry: false,
  })
  const state = external ? remote : local
  return (
    <div className="song-search">
      <div role="group" aria-label="Search source">
        <button aria-pressed={!external} onClick={() => setExternal(false)}>
          Library
        </button>
        <button aria-pressed={external} onClick={() => setExternal(true)}>
          MusicBrainz
        </button>
      </div>
      <form
        onSubmit={(event) => {
          event.preventDefault()
          if (external && !remote.isPending && text.trim().length >= 2)
            remote.mutate(new URLSearchParams({ q: text.trim(), artist: artist.trim() }))
        }}
      >
        <input
          type="search"
          aria-label="Find songs"
          placeholder={external ? 'Song title' : 'Song, artist or album'}
          maxLength={200}
          value={text}
          onChange={(e) => {
            setText(e.target.value)
            remote.reset()
          }}
        />
        {!external && (
          <select
            aria-label="Sort tracks"
            value={order.sort}
            onChange={(e) => {
              order.change(e.target.value)
              setPage({ q, offset: 0 })
            }}
          >
            {order.options.map((name) => (
              <option key={name}>{name}</option>
            ))}
          </select>
        )}
        {external && (
          <>
            <input
              aria-label="Artist"
              placeholder="Artist (optional)"
              maxLength={200}
              value={artist}
              onChange={(e) => {
                setArtist(e.target.value)
                remote.reset()
              }}
            />
            <button className="primary" disabled={remote.isPending || text.trim().length < 2}>
              <Search /> Search
            </button>
          </>
        )}
      </form>
      {external && remote.isIdle && (
        <p>
          Enter at least two characters to search MusicBrainz. You can play matches in your library.
        </p>
      )}
      {state.isPending && <p role="status">Finding songs…</p>}
      {order.error && <p role="alert">{order.error}</p>}
      {state.error && <p role="alert">{state.error.message}</p>}
      {state.data?.length === 0 && (
        <p role="status">
          {!external && !q ? 'No tracks yet. Import music to listen here.' : 'No songs found.'}
        </p>
      )}
      <ul>
        {external
          ? remote.data?.map((hit) => (
              <SongRow
                key={hit.musicbrainzId}
                song={{ ...hit, id: hit.fileId, album: hit.albumTitle, artist: hit.artistName }}
                open={open}
                close={close}
              />
            ))
          : local.data
              ?.slice(0, pageSize)
              .map((song) => <SongRow key={song.id} song={song} open={open} close={close} />)}
      </ul>
      {!external && (offset > 0 || (local.data?.length ?? 0) > pageSize) && (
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
  )
}
