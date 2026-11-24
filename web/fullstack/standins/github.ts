/**
 * A stand-in for GitHub's releases API, answering what the server asks
 * (`GET /repos/<owner>/<name>/releases?per_page=30` with `If-None-Match`):
 * the releases a test sets, `304` for an unchanged list, and on request a
 * failure (`500`) or the rate limit (`403` with `x-ratelimit-remaining: 0`).
 * The server reaches it through `ICV_TEST_GITHUB_API`.
 */
import { createHash } from 'node:crypto'

import { serve, type Recorded, type Reply, type StandIn } from './http'

/** The service's repository and the QNAP package's. */
export const serviceRepository = 'ctsite/icloud-vault'
export const packageRepository = 'ctsite/icloud-vault-qnap'

export type GithubMode = 'normal' | 'failing' | { rateLimitedUntil: number }

export interface GithubRelease {
  tag_name: string
  name: string
  draft: boolean
  prerelease: boolean
  published_at: string
  body: string
  html_url: string
}

export interface ReleaseNotes {
  summary?: string
  added?: string[]
  fixed?: string[]
  beforeYouUpgrade?: string[]
  /** An image by digest; the default is a made-up digest of the project's own image. */
  image?: string | null
  /** The oldest QNAP package that can run it. */
  requiresPackage?: string
  prerelease?: boolean
  publishedAt?: string
  repository?: string
}

/** A digest of the project's image, made from the version (it is never pulled). */
export function imageFor(version: string): string {
  const digest = createHash('sha256').update(`icloud-vault ${version}`).digest('hex')
  return `ghcr.io/ctsite/icloud-vault@sha256:${digest}`
}

/** A release as GitHub lists it, with notes in the format the server reads. */
export function release(version: string, notes: ReleaseNotes = {}): GithubRelease {
  const repository = notes.repository ?? serviceRepository
  const lines: string[] = []
  if (notes.summary) lines.push(notes.summary, '')
  const group = (title: string, items?: string[]) => {
    if (!items?.length) return
    lines.push(`## ${title}`, ...items.map((item) => `- ${item}`), '')
  }
  group('Added', notes.added)
  group('Fixed', notes.fixed)
  group('Before you upgrade', notes.beforeYouUpgrade)
  const image = notes.image === undefined ? imageFor(version) : notes.image
  if (image) lines.push(`Image: \`${image}\``)
  if (notes.requiresPackage) lines.push(`Requires package: ${notes.requiresPackage}`)
  return {
    tag_name: `v${version}`,
    name: version,
    draft: false,
    prerelease: notes.prerelease ?? false,
    published_at: notes.publishedAt ?? '2026-11-20T08:00:00Z',
    body: lines.join('\n'),
    html_url: `https://github.com/${repository}/releases/tag/v${version}`,
  }
}

export interface GithubStandIn extends StandIn {
  setReleases: (repository: string, releases: GithubRelease[]) => void
  setMode: (mode: GithubMode) => void
  /** The requests for a repository's releases. */
  releaseRequests: (repository?: string) => Recorded[]
}

/** FNV-1a, as the test kit's stand-in makes its ETags. */
function fnv(text: string): string {
  let hash = 0xcbf29ce484222325n
  for (const byte of Buffer.from(text)) {
    hash ^= BigInt(byte)
    hash = (hash * 0x100000001b3n) & 0xffffffffffffffffn
  }
  return hash.toString(16)
}

export async function startGithub(): Promise<GithubStandIn> {
  const releases = new Map<string, GithubRelease[]>()
  let mode: GithubMode = 'normal'
  const standIn = await serve((request): Reply => {
    if (mode === 'failing') return { status: 500, body: {} }
    if (typeof mode === 'object') {
      return {
        status: 403,
        headers: {
          'x-ratelimit-remaining': '0',
          'x-ratelimit-reset': String(Math.floor(mode.rateLimitedUntil / 1000)),
        },
        body: { message: 'API rate limit exceeded' },
      }
    }
    const repository = /^\/repos\/([^/]+\/[^/]+)\/releases$/.exec(request.path)?.[1]
    if (request.method !== 'GET' || !repository) {
      return { status: 404, body: { message: 'Not Found' } }
    }
    const body = JSON.stringify(releases.get(repository) ?? [])
    const etag = `"${fnv(body)}"`
    if (request.headers['if-none-match'] === etag) {
      return { status: 304, headers: { etag } }
    }
    return { status: 200, headers: { etag, 'content-type': 'application/json' }, body }
  })
  return {
    ...standIn,
    setReleases: (repository, list) => releases.set(repository, list),
    setMode: (next) => {
      mode = next
    },
    releaseRequests: (repository = serviceRepository) =>
      standIn.requests.filter((r) => r.path === `/repos/${repository}/releases`),
  }
}
