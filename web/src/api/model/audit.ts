/**
 * The audit log (docs/api/audit.md): administrative actions and sign-ins,
 * newest first. The server implements `GET /audit`; the types follow its
 * `AuditEntryView` and `AuditPage` (checked in src/api/generated/compat.ts).
 * The time filter and the lists of actions are additions.
 */
import type { MessageArgs } from '../types'

export interface AuditEntry {
  id: string
  at: string
  /** The user who did it; null for the service itself or an API token. */
  actorUserId: string | null
  actorTokenId: string | null
  /** The actor's user name when it was written; `system` for the service, `token:<name>` for a token. */
  actorName: string | null
  /** What happened, such as `user.create`. */
  action: string
  /** What it was done to: `user`, `token`, `integration`… */
  targetType: string | null
  targetId: string | null
  accountId: string | null
  /** The client's address. */
  ip: string | null
  /** What the action recorded besides (names, roles, ports). */
  detail: Record<string, unknown>
  /** The summary: an English message key with {placeholders}. */
  message: string
  args: MessageArgs
}

export interface AuditPage {
  items: AuditEntry[]
  /** Pass as `before` for the next page; null at the end. */
  nextBefore: string | null
}

/** Which entries to list (`GET /audit`); all optional. */
export interface AuditQuery {
  /** Only entries about this iCloud account. */
  account?: string
  /**
   * An action (`user.create`). Addition: several, comma-separated, each
   * exact or a prefix ending in `.*` (`token.*,integration.*`).
   */
  action?: string
  /** Only what this user did. */
  actor?: string
  /** Addition: only entries at or after this time (RFC 3339). */
  since?: string
  before?: string
  /** 1 to 500, default 100. */
  limit?: number
}

/** The kinds of action the page filters by, and the `action` filter each sends. */
export const auditKinds = {
  sign_in: 'auth.*',
  users: 'user.*,setup.*',
  access: 'access.*',
  accounts: 'account.*,files.*',
  settings: 'settings.*,network.*,channel.*',
  integrations: 'token.*,integration.*',
} as const

export type AuditKind = keyof typeof auditKinds
