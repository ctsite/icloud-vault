/**
 * Starts the real server (`icloud-vault serve`, built with this website
 * embedded) for the full-stack tests: a temporary data folder, free ports,
 * the log kept for reading the setup code the way an operator would.
 */
import { spawn, execFileSync, type ChildProcess } from 'node:child_process'
import { mkdtempSync, mkdirSync, rmSync } from 'node:fs'
import { createServer } from 'node:net'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))

/** The server binary: `ICV_SERVER_BIN`, else the debug build in `CARGO_TARGET_DIR` (or the repository's target/). */
export function serverBinary(): string {
  return (
    process.env.ICV_SERVER_BIN ??
    join(process.env.CARGO_TARGET_DIR ?? join(here, '..', '..', 'target'), 'debug', 'icloud-vault')
  )
}

/** A port nobody listens on right now. */
export function freePort(): Promise<number> {
  return new Promise((resolve, reject) => {
    const probe = createServer()
    probe.unref()
    probe.on('error', reject)
    probe.listen(0, '127.0.0.1', () => {
      const address = probe.address()
      const port = typeof address === 'object' && address ? address.port : 0
      probe.close(() => resolve(port))
    })
  })
}

export interface RunningServer {
  /** `http://127.0.0.1:<port>` */
  url: string
  httpPort: number
  dataDir: string
  /** Everything the server has logged so far. */
  log: () => string
  /** The first-run setup code, read from the log. */
  setupCode: () => string
  /** Runs a rescue command (`icloud-vault <args>`) against the same data folder. */
  command: (...args: string[]) => string
  /** Runs SQL against the catalog (to age a session, for example). */
  sql: (statement: string) => string
  stop: () => Promise<void>
}

function waitFor(child: ChildProcess, output: () => string, pattern: RegExp, ms: number) {
  return new Promise<void>((resolve, reject) => {
    const started = Date.now()
    const timer = setInterval(() => {
      if (pattern.test(output())) {
        clearInterval(timer)
        resolve()
      } else if (child.exitCode !== null || Date.now() - started > ms) {
        clearInterval(timer)
        reject(new Error(`the server did not start:\n${output()}`))
      }
    }, 50)
  })
}

export async function startServer(): Promise<RunningServer> {
  const binary = serverBinary()
  const dataDir = mkdtempSync(join(tmpdir(), 'icv-fullstack-'))
  const photos = join(dataDir, 'photos')
  mkdirSync(photos)
  const httpPort = await freePort()
  const env = {
    ...process.env,
    ICV_DATA_DIR: dataDir,
    ICV_CACHE_DIR: join(dataDir, 'cache'),
    ICV_PHOTO_ROOTS: photos,
    ICV_BIND: '127.0.0.1',
    ICV_LOG: 'info',
    ICV_LOG_FORMAT: 'text',
    NO_COLOR: '1',
  }
  const command = (...args: string[]) =>
    execFileSync(binary, args, { env, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] })
  // The port goes into the stored settings (not the environment, which would
  // override the settings page), so the network page can change it.
  command('network', 'set', '--http-port', String(httpPort))
  let output = ''
  const child = spawn(binary, ['serve'], { env, stdio: ['ignore', 'pipe', 'pipe'] })
  child.stdout.on('data', (chunk: Buffer) => (output += chunk.toString()))
  child.stderr.on('data', (chunk: Buffer) => (output += chunk.toString()))
  await waitFor(child, () => output, /served over HTTP/, 30_000)
  return {
    url: `http://127.0.0.1:${httpPort}`,
    httpPort,
    dataDir,
    log: () => output,
    setupCode: () => {
      const match = /first-run setup code: ([A-Z0-9-]+)/.exec(output)
      if (!match?.[1]) throw new Error(`no setup code in the log:\n${output}`)
      return match[1]
    },
    command,
    sql: (statement) =>
      execFileSync('sqlite3', [join(dataDir, 'icloud-vault.db'), statement], {
        encoding: 'utf8',
      }),
    stop: () =>
      new Promise<void>((resolve) => {
        const done = () => {
          rmSync(dataDir, { recursive: true, force: true })
          resolve()
        }
        if (child.exitCode !== null) {
          done()
          return
        }
        child.once('exit', done)
        child.kill('SIGTERM')
        setTimeout(() => child.kill('SIGKILL'), 10_000).unref()
      }),
  }
}
