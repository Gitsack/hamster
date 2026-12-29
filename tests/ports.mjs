import { once } from 'node:events'
import { createServer } from 'node:net'

// Ask the kernel for an unused loopback port. A fixed port can clash with another suite, or
// with an outgoing connection that was given the same number as its source port. Linux
// prefers even source ports and gives out odd ones here, so the port stays free until used.
export async function freePort() {
  const server = createServer().listen(0, '127.0.0.1')
  await once(server, 'listening')
  const { port } = server.address()
  server.close()
  await once(server, 'close')
  return port
}
