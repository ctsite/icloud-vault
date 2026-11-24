/**
 * A small HTTP server on a free loopback port for the stand-ins of the
 * full-stack tests: it records every request and lets a handler answer.
 */
import { createServer, type IncomingHttpHeaders, type ServerResponse } from 'node:http'

export interface Recorded {
  method: string
  /** The path without the query. */
  path: string
  query: URLSearchParams
  headers: IncomingHttpHeaders
  body: string
}

export interface Reply {
  status: number
  headers?: Record<string, string>
  body?: string | object
}

export interface StandIn {
  /** `http://127.0.0.1:<port>` */
  url: string
  /** Every request so far, oldest first. */
  requests: Recorded[]
  close: () => Promise<void>
}

function send(res: ServerResponse, reply: Reply) {
  const body =
    reply.body === undefined
      ? ''
      : typeof reply.body === 'string'
        ? reply.body
        : JSON.stringify(reply.body)
  const headers: Record<string, string> = { ...reply.headers }
  if (typeof reply.body === 'object' && !headers['content-type']) {
    headers['content-type'] = 'application/json'
  }
  res.writeHead(reply.status, headers)
  res.end(body)
}

/** Starts a stand-in that answers each request with `handle`. */
export function serve(handle: (request: Recorded) => Reply): Promise<StandIn> {
  const requests: Recorded[] = []
  const server = createServer((req, res) => {
    const chunks: Buffer[] = []
    req.on('data', (chunk: Buffer) => chunks.push(chunk))
    req.on('end', () => {
      const url = new URL(req.url ?? '/', 'http://127.0.0.1')
      const request: Recorded = {
        method: req.method ?? 'GET',
        path: url.pathname,
        query: url.searchParams,
        headers: req.headers,
        body: Buffer.concat(chunks).toString('utf8'),
      }
      requests.push(request)
      let reply: Reply
      try {
        reply = handle(request)
      } catch (error) {
        reply = { status: 500, body: { message: String(error) } }
      }
      send(res, reply)
    })
  })
  return new Promise((resolve, reject) => {
    server.on('error', reject)
    server.listen(0, '127.0.0.1', () => {
      const address = server.address()
      const port = typeof address === 'object' && address ? address.port : 0
      resolve({
        url: `http://127.0.0.1:${port}`,
        requests,
        close: () =>
          new Promise<void>((done) => {
            server.closeAllConnections()
            server.close(() => done())
          }),
      })
    })
  })
}
