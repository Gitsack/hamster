import { MapPinOff } from 'lucide-react'

export function NotFound() {
  return (
    <div className="empty">
      <MapPinOff />
      <h1>Page not found</h1>
      <p>Nothing you can open lives at this address. Check the link, or start from the dashboard.</p>
      <a className="empty-action" href="#/tools/overview">
        Go to dashboard
      </a>
    </div>
  )
}
