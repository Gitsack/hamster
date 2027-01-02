/** A failed API call. Provider errors say which service failed and whether trying again can help. */
export class ApiError extends Error {
  status: number
  provider?: string
  retryable: boolean
  /** The whole answer, for errors that carry more than a message. */
  body: unknown
  constructor(
    message: string,
    status: number,
    provider?: string,
    retryable = false,
    body?: unknown
  ) {
    super(message)
    this.name = 'ApiError'
    this.status = status
    this.provider = provider
    this.retryable = retryable
    this.body = body
  }
}

/** The browser got no answer at all. Its own wording, such as "Failed to fetch", says little. */
export class ConnectionError extends Error {
  constructor(
    message = 'Hamster is not answering. Check that the server is running and that this device can reach it.'
  ) {
    super(message)
    this.name = 'ConnectionError'
  }
}

/** Why a list did not load and what to do. Only a missing answer points at the connection. */
export function loadAdvice(error: Error): string {
  if (error instanceof ConnectionError) return error.message
  if (!(error instanceof ApiError))
    return 'Hamster’s answer could not be read. Try again in a moment.'
  const { status } = error
  if (status === 403)
    return 'You do not have permission to see this. Ask the person who runs Hamster to check your access.'
  if (status === 429) return 'Hamster received too many requests. Wait a moment, then try again.'
  if (status >= 502 && status <= 504)
    return `Hamster is not ready (error ${status}). It may be restarting, so try again in a moment.`
  if (status >= 500)
    return `Hamster ran into a problem (error ${status}). Try again. If it keeps happening, the server log has the details.`
  return `Hamster could not answer this request (error ${status}). Try again in a moment.`
}

export function apiError(status: number, problem: unknown): ApiError {
  const body = (problem ?? {}) as { error?: unknown; provider?: unknown; retryable?: unknown }
  const error = body.error as { message?: unknown } | string | undefined
  const message =
    typeof error === 'string'
      ? error
      : typeof error?.message === 'string'
        ? error.message
        : 'Request failed (' + status + ').'
  return new ApiError(
    message,
    status,
    typeof body.provider === 'string' ? body.provider : undefined,
    body.retryable === true,
    problem
  )
}

export function canRetry(error: unknown) {
  return error instanceof ApiError && error.retryable
}
