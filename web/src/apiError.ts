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
