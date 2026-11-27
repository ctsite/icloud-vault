/**
 * The example analysis service of the repository (`examples/webhook-tagger`,
 * `icv-example-tagger`): it receives signed webhooks for new photos, reads
 * each photo with its API token and writes labels back as an annotation.
 */
import { spawn } from 'node:child_process'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

import { freePort } from '../server'

const here = dirname(fileURLToPath(import.meta.url))

export function taggerBinary(): string {
  return (
    process.env.ICV_TAGGER_BIN ??
    join(
      process.env.CARGO_TARGET_DIR ?? join(here, '..', '..', '..', 'target'),
      'debug',
      'icv-example-tagger',
    )
  )
}

export interface Tagger {
  /** Where the webhook goes. */
  webhookUrl: string
  log: () => string
  stop: () => Promise<void>
}

export async function startTagger(options: {
  vaultUrl: string
  token: string
  secret: string
  namespace: string
  /** The port to listen on (a free one when not given). */
  port?: number
}): Promise<Tagger> {
  const port = options.port ?? (await freePort())
  let output = ''
  const child = spawn(taggerBinary(), [], {
    env: {
      ...process.env,
      ICV_URL: options.vaultUrl,
      ICV_TOKEN: options.token,
      ICV_WEBHOOK_SECRET: options.secret,
      ICV_NAMESPACE: options.namespace,
      LISTEN: `127.0.0.1:${port}`,
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  })
  child.stdout.on('data', (chunk: Buffer) => (output += chunk.toString()))
  child.stderr.on('data', (chunk: Buffer) => (output += chunk.toString()))
  await new Promise<void>((resolve, reject) => {
    const started = Date.now()
    const timer = setInterval(() => {
      if (output.includes('listening on')) {
        clearInterval(timer)
        resolve()
      } else if (child.exitCode !== null || Date.now() - started > 15_000) {
        clearInterval(timer)
        reject(new Error(`the tagger did not start (${taggerBinary()}):\n${output}`))
      }
    }, 50)
  })
  return {
    webhookUrl: `http://127.0.0.1:${port}/webhook`,
    log: () => output,
    stop: () =>
      new Promise<void>((resolve) => {
        if (child.exitCode !== null) {
          resolve()
          return
        }
        child.once('exit', () => resolve())
        child.kill('SIGTERM')
        setTimeout(() => child.kill('SIGKILL'), 5_000).unref()
      }),
  }
}
