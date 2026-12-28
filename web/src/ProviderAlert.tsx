import { RotateCw } from 'lucide-react'
import { canRetry } from './apiError'

/** A lookup error with a retry action when the provider may answer later. */
export function ProviderAlert({ error, retry }: { error: unknown; retry: () => void }) {
  if (!error) return null
  return (
    <p role="alert" className="provider-alert">
      {error instanceof Error ? error.message : String(error)}
      {canRetry(error) && (
        <button type="button" onClick={retry}>
          <RotateCw aria-hidden /> Try again
        </button>
      )}
    </p>
  )
}
