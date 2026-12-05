/**
 * The test kit's stand-in for Apple and iCloud Photos (`icv-stand-in`,
 * docs/testing-stand-in.md): Apple's sign-in service and a deterministic
 * synthetic photo library on one loopback port, GitHub's releases API on
 * another. A test starts one, gives the server its environment, links an
 * account with one of its Apple IDs and lets the first sync fill the
 * library.
 */
import { spawn } from 'node:child_process'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))

/** The program: `ICV_STANDIN_BIN`, else the debug build beside the server's. */
export function standInBinary(): string {
  return (
    process.env.ICV_STANDIN_BIN ??
    join(
      process.env.CARGO_TARGET_DIR ?? join(here, '..', '..', '..', 'target'),
      'debug',
      'icv-stand-in',
    )
  )
}

export interface ICloudOptions {
  /** Items of the synthetic library (the program's default is 60). */
  items?: number
  /** Apple IDs that sign in; they all see the same library, as separate accounts. */
  appleIds?: string[]
  /** The code the trusted devices always show. */
  code?: string
  /** Items that leave iCloud once the first sync has listed and downloaded the library. */
  gone?: number
  failures?: string[]
  /** More items: PNG screenshots (the kind freeing iCloud storage offers). */
  png?: number
  /** iCloud Drive holds the stand-in's small sample (folders, files of several kinds, two apps). */
  drive?: boolean
  /**
   * Two shared albums (docs/testing-stand-in.md): "Garden party", which the
   * account shares (the older kind: four photos by two people and a video),
   * and "Mountain trip", shared with it (three photos), plus an empty album
   * of the newer kind.
   */
  sharedAlbums?: boolean
}

export interface ICloudStandIn {
  /** For the server's environment. */
  env: { ICV_TEST_ICLOUD_BASE: string; ICV_TEST_GITHUB_API: string }
  appleIds: string[]
  password: string
  code: string
  /** What the library holds (the program says it as it starts). */
  items: number
  hidden: number
  videos: number
  livePhotos: number
  heic: number
  screenshots: number
  albums: { name: string; items: number }[]
  /** The people named in the library (made-up names), and how many items not hidden show each. */
  people: { name: string; items: number }[]
  gone: number
  /**
   * Resolves once the `gone` items have left iCloud (about five quiet
   * seconds after the first sync; a sync in between delays it).
   */
  leftICloud: (timeoutMs?: number) => Promise<void>
  stop: () => Promise<void>
}

interface Ready {
  icloud: string
  github: string
  appleIds: string[]
  password: string
  code: string | null
  items: number
  hidden: number
  videos: number
  livePhotos: number
  heic: number
  screenshots: number
  albums: { name: string; items: number }[]
  people: { name: string; items: number }[]
  gone: number
}

export function startICloud(options: ICloudOptions = {}): Promise<ICloudStandIn> {
  const code = options.code ?? '135791'
  const args = ['--code', code]
  if (options.items !== undefined) args.push('--items', String(options.items))
  for (const id of options.appleIds ?? []) args.push('--apple-id', id)
  if (options.gone) args.push('--gone', String(options.gone))
  if (options.png) args.push('--png', String(options.png))
  if (options.drive) args.push('--drive')
  if (options.sharedAlbums) args.push('--shared-albums')
  for (const failure of options.failures ?? []) args.push('--failure', failure)
  const child = spawn(standInBinary(), args, { stdio: ['ignore', 'pipe', 'pipe'] })
  let output = ''
  let errors = ''
  child.stderr.on('data', (chunk: Buffer) => (errors += chunk.toString()))
  const stop = () =>
    new Promise<void>((resolve) => {
      if (child.exitCode !== null || child.signalCode !== null) {
        resolve()
        return
      }
      child.once('exit', () => resolve())
      child.kill('SIGTERM')
      setTimeout(() => child.kill('SIGKILL'), 5_000).unref()
    })
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      void stop()
      reject(new Error(`icv-stand-in did not start:\n${output}${errors}`))
    }, 20_000)
    child.on('error', (error) => {
      clearTimeout(timer)
      reject(new Error(`icv-stand-in could not run (${standInBinary()}): ${error.message}`))
    })
    child.stdout.on('data', (chunk: Buffer) => {
      output += chunk.toString()
      const line = output.split('\n').find((l) => l.startsWith('{'))
      if (!line || !output.slice(output.indexOf(line)).includes('\n')) return
      clearTimeout(timer)
      const ready = JSON.parse(line) as Ready
      resolve({
        env: { ICV_TEST_ICLOUD_BASE: ready.icloud, ICV_TEST_GITHUB_API: ready.github },
        appleIds: ready.appleIds,
        password: ready.password,
        code,
        items: ready.items,
        hidden: ready.hidden,
        videos: ready.videos,
        livePhotos: ready.livePhotos,
        heic: ready.heic,
        screenshots: ready.screenshots,
        albums: ready.albums,
        people: ready.people,
        gone: ready.gone,
        leftICloud: (timeoutMs = 30_000) =>
          new Promise<void>((done, fail) => {
            const started = Date.now()
            const check = setInterval(() => {
              if (errors.includes('items left iCloud')) {
                clearInterval(check)
                done()
              } else if (Date.now() - started > timeoutMs) {
                clearInterval(check)
                fail(new Error(`no items left iCloud within ${timeoutMs} ms:\n${errors}`))
              }
            }, 100)
          }),
        stop,
      })
    })
  })
}
