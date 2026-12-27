import { BookOpen, Clapperboard, File, Headphones, Music2, Tv, Inbox } from 'lucide-react'
import type { ReactNode } from 'react'

export const types = [
  ['movie', 'movies', 'Movies', Clapperboard],
  ['episode', 'tv', 'TV episodes', Tv],
  ['track', 'music', 'Tracks', Music2],
  ['book', 'books', 'Books', BookOpen],
  ['audiobook', 'audiobooks', 'Audiobooks', Headphones],
] as const

export function mediaKind(media?: string) {
  return types.find(([kind, category]) => media === kind || media === category)
}

export function fileSize(value?: string | number | null) {
  if (value == null || !Number.isFinite(Number(value))) return ''
  const bytes = Number(value)
  const unit = Math.min(4, Math.max(0, Math.floor(Math.log(Math.max(bytes, 1)) / Math.log(1024))))
  return (
    (bytes / 1024 ** unit).toFixed(unit ? 1 : 0) + ' ' + ['B', 'KiB', 'MiB', 'GiB', 'TiB'][unit]
  )
}

export function ImportRow({
  kind,
  title,
  path,
  meta,
  actions,
  children,
}: {
  kind?: string
  title?: string
  path?: string
  meta?: ReactNode
  actions?: ReactNode
  children?: ReactNode
}) {
  const Icon = mediaKind(kind)?.[3] ?? File
  const label = title || path?.split('/').pop()
  return (
    <div className="import-row">
      <div className="import-row-main">
        <span className="import-art">
          <Icon />
        </span>
        <div>
          <strong>{label}</strong>
          {meta && <div className="import-meta">{meta}</div>}
          {path && path !== label && <code>{path}</code>}
        </div>
      </div>
      {actions && <div className="import-buttons">{actions}</div>}
      {children && <div className="import-extra">{children}</div>}
    </div>
  )
}

export function ImportEmpty({ children }: { children: ReactNode }) {
  return (
    <div className="import-empty">
      <Inbox />
      {children}
    </div>
  )
}
