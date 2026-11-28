/**
 * Starts the real server (`icloud-vault serve`, built with this website
 * embedded) for the full-stack tests: a temporary data folder, free ports,
 * the log kept for reading the setup code the way an operator would.
 *
 * The server never talks to GitHub or Apple: every server gets loopback
 * stand-ins for both (`ICV_TEST_GITHUB_API`, `ICV_TEST_ICLOUD_BASE`, which
 * debug builds accept), by default an address where nothing listens.
 */
import { spawn, execFileSync, type ChildProcess } from 'node:child_process'
import { mkdtempSync, mkdirSync, realpathSync, rmSync } from 'node:fs'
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

/** Where nothing listens: a stand-in address for services a test does not use. */
export const nowhere = 'http://127.0.0.1:9'

export interface ServerOptions {
  /**
   * More environment for `serve` (and the commands run beside it), e.g. the
   * address of a stand-in. Every `ICV_` variable of the test run itself is
   * left out, so only these reach the server.
   */
  env?: Record<string, string>
  /**
   * Runs before `serve` starts, with the data folder free: commands that
   * take the data folder's lock, such as `account add`.
   */
  prepare?: (server: Pick<RunningServer, 'command' | 'dataDir' | 'backups'>) => void
  /** The HTTP port (default: a free one). */
  httpPort?: number
}

export interface RunningServer {
  /** `http://127.0.0.1:<port>` */
  url: string
  httpPort: number
  dataDir: string
  /** The allowed backup root (`ICV_BACKUP_ROOTS`, `/icloud` in the container), inside the data folder. */
  backups: string
  /** Everything the server has logged so far. */
  log: () => string
  /** The first-run setup code, read from the log. */
  setupCode: () => string
  /** Runs a rescue command (`icloud-vault <args>`) against the same data folder. */
  command: (...args: string[]) => string
  /** Runs SQL against the catalog (to age a session, for example). */
  sql: (statement: string) => string
  /**
   * Stops the server and starts it again on the same data folder with `env`
   * added to its environment, as a container created anew (the QNAP
   * package's port change); `url` and `httpPort` follow `ICV_HTTP_PORT`.
   */
  restart: (env: Record<string, string>) => Promise<void>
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

/** The environment of the test run without its own `ICV_` variables. */
function inherited(): Record<string, string> {
  const env: Record<string, string> = {}
  for (const [key, value] of Object.entries(process.env)) {
    if (value !== undefined && !key.startsWith('ICV_')) env[key] = value
  }
  return env
}

/** Lines a debug build logs when it ignores a stand-in and would use the real service. */
const refusedStandIn = /ICV_TEST_ICLOUD_BASE is ignored|ICV_TEST_GITHUB_API must be/

export async function startServer(options: ServerOptions = {}): Promise<RunningServer> {
  const binary = serverBinary()
  // The real path (macOS's temporary folder is behind a symbolic link), so
  // paths the server reports compare equal to the test's.
  const dataDir = realpathSync(mkdtempSync(join(tmpdir(), 'icv-fullstack-')))
  const backups = join(dataDir, 'icloud')
  mkdirSync(backups)
  const httpPort = options.httpPort ?? (await freePort())
  let env: Record<string, string> = {
    ...inherited(),
    ICV_TEST_GITHUB_API: nowhere,
    ICV_TEST_ICLOUD_BASE: nowhere,
    ...options.env,
    ICV_DATA_DIR: dataDir,
    ICV_CACHE_DIR: join(dataDir, 'cache'),
    ICV_BACKUP_ROOTS: backups,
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
  options.prepare?.({ command, dataDir, backups })
  let output = ''
  let child: ChildProcess
  const launch = async () => {
    let mine = ''
    const started = spawn(binary, ['serve'], { env, stdio: ['ignore', 'pipe', 'pipe'] })
    started.stdout.on('data', (chunk: Buffer) => {
      output += chunk.toString()
      mine += chunk.toString()
    })
    started.stderr.on('data', (chunk: Buffer) => {
      output += chunk.toString()
      mine += chunk.toString()
    })
    child = started
    await waitFor(started, () => mine, /served over HTTP/, 30_000)
    if (refusedStandIn.test(mine)) {
      started.kill('SIGKILL')
      throw new Error(`the server refused a stand-in and would use the real service:\n${output}`)
    }
  }
  const ended = (running: ChildProcess) =>
    new Promise<void>((resolve) => {
      if (running.exitCode !== null || running.signalCode !== null) {
        resolve()
        return
      }
      running.once('exit', () => resolve())
      running.kill('SIGTERM')
      setTimeout(() => running.kill('SIGKILL'), 10_000).unref()
    })
  await launch()
  const server: RunningServer = {
    url: `http://127.0.0.1:${httpPort}`,
    httpPort,
    dataDir,
    backups,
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
    restart: async (more) => {
      await ended(child)
      env = { ...env, ...more }
      const port = Number(env.ICV_HTTP_PORT ?? server.httpPort)
      server.httpPort = port
      server.url = `http://127.0.0.1:${port}`
      await launch()
    },
    stop: async () => {
      await ended(child)
      rmSync(dataDir, { recursive: true, force: true })
    },
  }
  return server
}
