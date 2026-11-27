/**
 * A pass-through in front of the iCloud stand-in, for what the stand-in
 * program cannot be told from outside: holding each `records/modify`
 * (so a run of several batches can be stopped in the middle), and
 * answering it busy with a wait longer than the server takes (so a run
 * ends with what it could not send); answering any request Apple's way of
 * asking to slow down (503 `THROTTLED`, with or without `Retry-After`);
 * holding the downloads (so a run's progress can be watched). Everything
 * else goes through as it
 * is; the stand-in's own address in JSON answers (the CloudKit and
 * download URLs it hands out) is rewritten to this one, so those come
 * here too.
 */
import { createServer, request as httpRequest, type IncomingMessage } from 'node:http'

import { freePort } from '../server'

export interface ICloudProxy {
  /** For `ICV_TEST_ICLOUD_BASE`. */
  url: string
  /** Holds each `records/modify` this long before passing it on (0: not at all). */
  delayModify: (ms: number) => void
  /** From the nth `records/modify` on (1-based), answers busy and asks for two minutes; null: never. */
  busyFrom: (n: number | null) => void
  /** How many `records/modify` requests came, and how many of them were passed on. */
  modifyRequests: () => { received: number; passed: number }
  /**
   * The next `times` requests whose path holds `part` are answered 503
   * `THROTTLED`, with `Retry-After: <seconds>` (none when null).
   */
  throttle: (part: string, times: number, seconds: number | null) => void
  /** Holds each request whose path holds `part` this long (0: not at all). */
  delay: (part: string, ms: number) => void
  stop: () => Promise<void>
}

function body(message: IncomingMessage): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    const chunks: Buffer[] = []
    message.on('data', (chunk: Buffer) => chunks.push(chunk))
    message.on('end', () => resolve(Buffer.concat(chunks)))
    message.on('error', reject)
  })
}

export async function startICloudProxy(target: string): Promise<ICloudProxy> {
  const port = await freePort()
  const url = `http://127.0.0.1:${String(port)}`
  const to = new URL(target)
  let delay = 0
  let busyAt: number | null = null
  let received = 0
  let passed = 0
  const throttles: { part: string; left: number; seconds: number | null }[] = []
  const delays = new Map<string, number>()
  const server = createServer((req, res) => {
    void (async () => {
      const sent = await body(req)
      const path = req.url ?? '/'
      const throttle = throttles.find((t) => t.left > 0 && path.includes(t.part))
      if (throttle) {
        throttle.left -= 1
        res.writeHead(503, {
          'content-type': 'application/json',
          ...(throttle.seconds === null ? {} : { 'retry-after': String(throttle.seconds) }),
        })
        res.end(
          JSON.stringify({ serverErrorCode: 'THROTTLED', reason: 'stand-in proxy: slow down' }),
        )
        return
      }
      for (const [part, ms] of delays) {
        if (ms > 0 && path.includes(part)) await new Promise((resolve) => setTimeout(resolve, ms))
      }
      if (path.includes('/records/modify')) {
        received += 1
        if (busyAt !== null && received >= busyAt) {
          res.writeHead(503, { 'content-type': 'application/json', 'retry-after': '120' })
          res.end(JSON.stringify({ serverErrorCode: 'THROTTLED', reason: 'stand-in proxy: busy' }))
          return
        }
        if (delay > 0) await new Promise((resolve) => setTimeout(resolve, delay))
        passed += 1
      }
      const headers = { ...req.headers, host: to.host }
      delete headers['content-length']
      const forward = httpRequest(
        {
          host: to.hostname,
          port: to.port,
          method: req.method,
          path,
          headers: { ...headers, 'content-length': String(sent.length) },
        },
        (answer) => {
          void body(answer).then((data) => {
            const type = answer.headers['content-type'] ?? ''
            const out = type.includes('json')
              ? Buffer.from(data.toString('utf8').replaceAll(target, url), 'utf8')
              : data
            const back = { ...answer.headers }
            delete back['content-length']
            delete back['transfer-encoding']
            res.writeHead(answer.statusCode ?? 502, {
              ...back,
              'content-length': String(out.length),
            })
            res.end(out)
          })
        },
      )
      forward.on('error', () => {
        res.writeHead(502)
        res.end()
      })
      forward.end(sent)
    })()
  })
  await new Promise<void>((resolve) => server.listen(port, '127.0.0.1', resolve))
  return {
    url,
    delayModify: (ms) => {
      delay = ms
    },
    busyFrom: (n) => {
      busyAt = n
    },
    modifyRequests: () => ({ received, passed }),
    throttle: (part, times, seconds) => {
      throttles.push({ part, left: times, seconds })
    },
    delay: (part, ms) => {
      delays.set(part, ms)
    },
    stop: () =>
      new Promise<void>((resolve) => {
        server.closeAllConnections()
        server.close(() => resolve())
      }),
  }
}
