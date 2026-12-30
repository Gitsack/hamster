import { useId, useRef, type ReactNode } from 'react'
import { Download, Ellipsis, File, Trash2 } from 'lucide-react'
import './media-files.css'

export function fileSize(bytes?: string | number) {
  if (bytes == null || !Number.isFinite(Number(bytes))) return ''
  const size = Number(bytes)
  if (size >= 1024 ** 3) return (size / 1024 ** 3).toFixed(2) + ' GiB'
  if (size >= 1024 ** 2) return (size / 1024 ** 2).toFixed(1) + ' MiB'
  return size.toLocaleString() + ' bytes'
}

type Props = {
  label: string
  path?: string
  size?: number | string
  info?: string
  quality?: ReactNode
  download?: string
  actions?: ReactNode
  remove?: () => void
  disabled?: boolean
  children?: ReactNode
}

export function FileRow({
  label,
  path,
  size,
  info,
  quality,
  download,
  actions,
  remove,
  disabled,
  children,
}: Props) {
  const button = useRef<HTMLButtonElement>(null)
  const menu = useId()
  const name = path?.split('/').pop() || label
  return (
    <div className="file-row">
      <File />
      <div className="file-description">
        <strong>{label}</strong>
        {size != null && <span>{fileSize(size)}</span>}
        {path && <code title={path}>{path}</code>}
        {info && <p title={info}>{info}</p>}
        {quality}
      </div>
      {(download || actions || remove) && (
        <>
          <button
            type="button"
            ref={button}
            className="icon"
            title="File actions"
            aria-label={'File actions for ' + name}
            popoverTarget={menu}
            disabled={disabled}
          >
            <Ellipsis />
          </button>
          <div
            className="file-actions"
            id={menu}
            popover="auto"
            role="group"
            aria-label={name}
            onBeforeToggle={(e) => {
              if (e.newState !== 'open') return
              const rect = button.current!.getBoundingClientRect()
              const style = e.currentTarget.style
              const above = rect.bottom > innerHeight - 200 && rect.top > innerHeight - rect.bottom
              style.right = Math.max(12, innerWidth - rect.right) + 'px'
              style.top = above ? 'auto' : rect.bottom + 4 + 'px'
              style.bottom = above ? innerHeight - rect.top + 4 + 'px' : 'auto'
              style.maxHeight =
                Math.max(60, (above ? rect.top : innerHeight - rect.bottom) - 16) + 'px'
            }}
            onClick={(e) => {
              if ((e.target as Element).closest('button,a')) e.currentTarget.hidePopover()
            }}
          >
            {actions}
            {download && (
              <a href={download} download>
                <Download />
                Download
              </a>
            )}
            {remove && (
              <button className="remove-file" aria-haspopup="dialog" onClick={remove}>
                <Trash2 /> Remove file
              </button>
            )}
          </div>
        </>
      )}
      {children}
    </div>
  )
}
