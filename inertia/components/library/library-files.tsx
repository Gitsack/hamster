import { Link } from '@inertiajs/react'
import { HugeiconsIcon } from '@hugeicons/react'
import { Download01Icon, PauseIcon, PlayIcon } from '@hugeicons/core-free-icons'
import { useAudioPlayer } from '@/contexts/audio_player_context'
import { Button } from '@/components/ui/button'
import { useShowMore } from '@/hooks/use_show_more'
import { MediaImage } from './media-image'

export interface DiskFile {
  id: string
  path: string
  format: string | null
  size: number
  addedAt: string
}

export interface SongFile extends DiskFile {
  title: string
  artist: string
  album: string
  albumId: string
  trackId: string | null
  duration: number | null
  coverUrl: string | null
}

export interface BookEntry {
  id: number
  title: string
  authorName: string | null
  coverUrl: string | null
  file?: DiskFile | null
}

function PlaySong({ song }: { song: SongFile }) {
  const player = useAudioPlayer()
  const current = String(player.currentTrack?.id) === song.id
  const label = (current && player.isPlaying ? 'Pause ' : 'Play ') + song.title
  return (
    <Button
      variant="ghost"
      size="icon"
      aria-label={label}
      title={label}
      onClick={() =>
        current ? player.toggle() : player.playAlbum(song.albumId, song.trackId ?? undefined)
      }
    >
      <HugeiconsIcon icon={current && player.isPlaying ? PauseIcon : PlayIcon} className="size-4" />
    </Button>
  )
}

export function SaveFile({
  fileId,
  kind,
  title,
}: {
  fileId: string
  kind: 'books' | 'tracks'
  title: string
}) {
  return (
    <Button variant="ghost" size="icon" asChild>
      <a
        href={`/api/v1/files/${kind}/${fileId}/download`}
        download
        aria-label={`Save ${title} to device`}
        title="Save to device"
      >
        <HugeiconsIcon icon={Download01Icon} className="size-4" />
      </a>
    </Button>
  )
}

function sizeLabel(bytes: number) {
  return bytes >= 1048576 ? (bytes / 1048576).toFixed(1) + ' MB' : Math.ceil(bytes / 1024) + ' KB'
}

export function LibraryFiles({ items }: { items: (SongFile | BookEntry)[] }) {
  const page = useShowMore(items)
  return (
    <>
      <div className="divide-y overflow-hidden rounded-lg border">
        {page.visibleItems.map((item) => {
          const song = 'albumId' in item ? item : null
          const file = 'albumId' in item ? item : item.file
          if (!file) return null
          const name = file.path.split(/[\\/]/).pop() || file.path
          const extension = name.includes('.') ? name.split('.').pop()?.toUpperCase() : undefined
          const format = [
            extension,
            file.format && file.format.toUpperCase() !== extension ? file.format : null,
          ]
            .filter(Boolean)
            .join(' · ')
          const credit =
            'albumId' in item
              ? [item.artist, item.album].filter(Boolean).join(' · ')
              : item.authorName
          const time = song?.duration
            ? Math.floor(song.duration / 60) + ':' + String(song.duration % 60).padStart(2, '0')
            : null
          return (
            <div
              key={file.id}
              className="flex items-center gap-2 px-2 py-2 hover:bg-accent/50 sm:gap-4 sm:px-3"
            >
              <Link
                href={song ? '/album/' + song.albumId : '/book/' + item.id}
                className="group flex min-w-0 flex-1 items-center gap-3 rounded-sm"
              >
                <div
                  className={`shrink-0 overflow-hidden rounded bg-muted ${song ? 'size-12' : 'h-15 w-10'}`}
                >
                  <MediaImage
                    src={item.coverUrl}
                    mediaType={song ? 'album' : 'books'}
                    alt=""
                    iconClassName="size-5"
                  />
                </div>
                <div className="min-w-0">
                  <div
                    className="truncate text-sm font-medium group-hover:underline"
                    title={item.title}
                  >
                    {item.title}
                  </div>
                  <div
                    className="truncate text-xs text-muted-foreground"
                    title={credit ?? undefined}
                  >
                    {credit}
                  </div>
                  <div className="readout truncate text-xs text-muted-foreground" title={file.path}>
                    {name}
                  </div>
                  <div className="readout text-xs text-muted-foreground sm:hidden">
                    {[time, extension || format, sizeLabel(file.size)].filter(Boolean).join(' · ')}
                  </div>
                </div>
              </Link>
              <div className="readout hidden text-right text-xs sm:block">
                <div>{[time, format].filter(Boolean).join(' · ')}</div>
                <div className="text-muted-foreground">{sizeLabel(file.size)}</div>
              </div>
              <div className="flex shrink-0">
                {song?.trackId && <PlaySong song={song} />}
                <SaveFile fileId={file.id} title={item.title} kind={song ? 'tracks' : 'books'} />
              </div>
            </div>
          )
        })}
      </div>
      {page.hasMore && (
        <div className="mt-4 text-center">
          <Button variant="outline" onClick={page.showMore}>
            Show more ({page.shownCount} of {page.totalCount})
          </Button>
        </div>
      )}
    </>
  )
}
