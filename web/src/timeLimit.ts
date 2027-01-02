/** Ends a request that gets no answer, so that it cannot hold up the next one. */
export async function timeLimit<T>(
  run: (signal: AbortSignal) => Promise<T>,
  outer?: AbortSignal,
  ms = 15000
): Promise<T> {
  const limit = new AbortController()
  const stop = () => limit.abort()
  if (outer?.aborted) stop()
  outer?.addEventListener('abort', stop)
  const timer = setTimeout(stop, ms)
  try {
    return await run(limit.signal)
  } finally {
    clearTimeout(timer)
    outer?.removeEventListener('abort', stop)
  }
}
