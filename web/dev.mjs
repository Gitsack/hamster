import { spawn } from 'node:child_process'
import { existsSync, readFileSync } from 'node:fs'
import { parseEnv } from 'node:util'
import { createServer } from 'vite'

// Keep database credentials out of the frontend process and Vite's env directory.
const read = (file) => (existsSync(file) ? parseEnv(readFileSync(file, 'utf8')) : {})
const env = { ...read('.env'), ...read('.env.local'), ...process.env }
if (!env.DB_HOST && !env.DATABASE_URL) {
  throw new Error('Set DB_HOST or DATABASE_URL in the repository .env first.')
}
const port = Number(env.PORT || 3333)
const api = '127.0.0.1:' + (env.HAMSTER_API_PORT || (port === 3334 ? 3335 : 3334))
const backend = spawn('./target/debug/hamster-server', [], {
  stdio: 'inherit',
  env: {
    HAMSTER_WRITABLE: 'true',
    HAMSTER_DOWNLOAD_ROOT: '/downloads',
    HAMSTER_MEDIA_ROOT: '/media',
    ...env,
    BIND_ADDR: api,
  },
})
let vite
let stopping = false
async function stop(code) {
  if (stopping) return
  stopping = true
  process.exitCode = code
  backend.kill()
  await vite?.close()
}
backend.on('exit', (code) => stop(code ?? 1))
backend.on('error', (err) => {
  console.error(err.message)
  void stop(1)
})
for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => stop(0))
try {
  while (!stopping) {
    await new Promise((resolve) => setTimeout(resolve, 200))
    const health = await fetch('http://' + api + '/health').catch(() => null)
    if (health?.ok) break
  }
  if (!stopping) {
    vite = await createServer({
      root: 'web',
      server: {
        host: env.HOST || '127.0.0.1',
        port,
        strictPort: true,
        proxy: { '/api': { target: 'http://' + api, xfwd: true }, '/health': 'http://' + api },
      },
    })
    if (!stopping) await vite.listen()
    if (stopping) await vite.close()
    else vite.printUrls()
  }
} catch (err) {
  console.error(err.message)
  await stop(1)
}
