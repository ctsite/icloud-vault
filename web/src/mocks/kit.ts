/**
 * What an area's mock handlers get from the core (handlers.ts): the state,
 * the request wrapper (latency, CSRF check, saving), the signed-in user,
 * error bodies, and the event bus. Each area keeps its handlers in
 * src/mocks/areas/<area>.ts and its own state under `db.areas[<area>]`.
 */
import type { HttpResponse, HttpResponseResolver } from 'msw'

import type { MockAccount, MockDb, MockUser } from './db'
import type { Audience } from './events'

import type {
  AccountSummary,
  ActingEndReason,
  MessageArgs,
  Problem,
  Session,
  UserSummary,
} from '@/api/types'

export interface MockStore {
  get: () => MockDb
  save: () => void
  /** Simulated latency in milliseconds. */
  latency?: number
}

export interface ProblemExtra {
  args?: MessageArgs
  fields?: Problem['fields']
  /** The English message; required for codes the core does not know. */
  message?: string
}

export interface MockKit {
  /** `/api/v1` */
  base: string
  store: MockStore
  /** Wraps a resolver: latency, the CSRF check on unsafe methods, the sync simulation's clock, saving the state. */
  route: (resolver: HttpResponseResolver) => HttpResponseResolver
  /** The signed-in user, or null (also while the second step is pending). */
  signedIn: (db: MockDb) => MockUser | null
  isAdmin: (user: MockUser) => boolean
  /** The session's own user: the super administrator while signed in as someone else, else `signedIn`. */
  self: (db: MockDb) => MockUser | null
  /** The super administrator while signed in as someone else; null otherwise. */
  actingAs: (db: MockDb) => MockUser | null
  /** Ends signing in as someone else (audited with the reason). */
  endActing: (db: MockDb, reason: ActingEndReason) => void
  /** A new CSRF token, as when the server renews the session. */
  rotate: (db: MockDb) => void
  /** The session as `GET /session` answers it (for endpoints that renew the session). */
  sessionBody: (db: MockDb) => Session
  /** An error body (application/problem+json). */
  problem: (status: number, code: string, extra?: ProblemExtra) => HttpResponse<Problem>
  /** `422 validation.failed` with a message per field. */
  validation: (
    fields: Record<string, { code: string; message: string; args?: MessageArgs }>,
  ) => HttpResponse<Problem>
  iso: (ms: number | null) => string | null
  summary: (user: MockUser) => UserSummary
  /** Whether the user can see the account's photos (owner, viewer). */
  canSee: (user: MockUser, account: MockAccount) => boolean
  accountSummary: (db: MockDb, user: MockUser, account: MockAccount) => AccountSummary
  readJson: <T>(request: Request) => Promise<Partial<T>>
  publish: (event: string, data: unknown, audience?: Audience) => void
  /** Adds an audit entry (shown in the audit log). */
  audit: (db: MockDb, entry: AuditInput) => void
}

export interface AuditInput {
  actor: MockUser | null
  action: string
  /** The English message key with {placeholders}, and its arguments. */
  message: string
  args: MessageArgs
  accountId?: string | null
  targetType?: string | null
  targetId?: string | null
  detail?: Record<string, unknown>
}

/** An area's state, created on first use and kept with the rest of the mock state. */
export function areaState<T>(db: MockDb, area: string, seed: () => T): T {
  const existing = db.areas[area] as T | undefined
  if (existing !== undefined) return existing
  const created = seed()
  db.areas[area] = created
  return created
}
