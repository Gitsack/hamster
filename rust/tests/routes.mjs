// Probe route registration on the disposable server without user credentials.
// A protected response indicates a matching route, not behavioral parity.
import { readFile } from 'node:fs/promises'
import assert from 'node:assert/strict'
export async function audit(base) {
  assert.match(base, /^http:\/\/127\.0\.0\.1:43338$/)
  const routes = (await readFile(new URL('../../start/routes.ts', import.meta.url), 'utf8')).split(
    '// API routes'
  )[1]
  const missing = []
  let count = 0
  for (const [, verb, path] of routes.matchAll(
    /router\s*\.\s*(get|post|put|delete|patch)\(\s*'([^']+)'/g
  )) {
    const method = verb.toUpperCase()
    const sample = path.replace(/:[\w]+/g, (match) =>
      match === ':list'
        ? 'skipped'
        : /number/i.test(match)
          ? '1'
          : '00000000-0000-4000-8000-000000000001'
    )
    const result = await fetch(base + '/api/v1' + sample, {
      method,
      ...(path === '/apikeys' && method === 'POST'
        ? {
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ name: 'Guest test' }),
          }
        : {}),
      signal: AbortSignal.timeout(3000),
      redirect: 'manual',
    })
    await result.body?.cancel()
    if (
      [404, 405].includes(result.status) ||
      (result.headers.has('allow') && !result.headers.get('allow').split(/, */).includes(method))
    )
      missing.push(method + ' ' + path)
    else
      assert.ok(
        [401, 403].includes(result.status),
        method + ' ' + path + ' returned ' + result.status + ' for a guest'
      )
    count++
  }
  console.log(
    count +
      ' original API declarations checked as a guest. ' +
      missing.length +
      ' did not match a method or path.'
  )
  assert.ok(count >= 314, 'Some API declarations were not inspected')
  assert.deepEqual(missing, [], 'Unmatched methods or paths in the original API')
}
