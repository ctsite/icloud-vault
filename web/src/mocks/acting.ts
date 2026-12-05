/**
 * Signing in as someone else in the mock (docs/api.md, "Signing in as
 * someone else"): who the session's own user is, the confirmation window,
 * beginning and ending (audited with the reason), and what is unavailable
 * meanwhile.
 */
import type { MockDb, MockUser } from './db'

import { unavailableWhileImpersonating } from '@/api/generated/server'
import { actingAuditMessages, type ActingEndReason } from '@/api/types'

/** The super administrator while signed in as someone else (the session's own user); null otherwise. */
export function actingAs(db: MockDb): MockUser | null {
  const id = db.session.impersonatorId
  if (!id || db.session.state !== 'authenticated') return null
  return db.users.find((u) => u.id === id) ?? null
}

/** How long a confirmation counts (a sign-in, `POST /session/elevate`, a start's confirmation). */
export const confirmationMs = 15 * 60_000
/** Signing in as someone ends after this long without activity. */
export const actingIdleMs = 60 * 60_000

/** The session's own user's last proof that still counts, if any. */
export function confirmation(db: MockDb): { at: number; with: 'password' | 'passkey' } | null {
  const now = Date.now()
  const at = db.session.confirmedAt ?? 0
  if (at > now - confirmationMs) return { at, with: db.session.confirmedWith ?? 'password' }
  return null
}

/**
 * Ends signing in as someone else: the session is the super administrator's
 * again, the hidden area closes, and the end is audited with its reason.
 */
export function endActing(db: MockDb, reason: ActingEndReason) {
  const admin = actingAs(db)
  const person = db.users.find((u) => u.id === db.session.userId)
  if (!admin) return
  const since = db.session.actingSince ?? Date.now()
  db.nextId += 1
  db.audit.push({
    id: `au_${db.nextId}`,
    at: Date.now(),
    actorUserId: admin.id,
    actorName: admin.username,
    action: 'auth.impersonation_end',
    message: actingAuditMessages[reason],
    args: {
      actor: admin.username,
      target: person?.username ?? '',
      ...(reason === 'idle' ? { minutes: actingIdleMs / 60_000 } : {}),
    },
    accountId: null,
    targetType: 'user',
    targetId: person?.id ?? null,
    detail: { reason, since, ...(reason === 'idle' ? { minutes: actingIdleMs / 60_000 } : {}) },
  })
  db.session.userId = admin.id
  db.session.impersonatorId = null
  db.session.actingSince = 0
  db.session.elevatedUntil = 0
  db.session.changeReason = reason
}

/** Whether `METHOD /api/v1/path` answers `403 auth.impersonating` while signed in as someone else. */
const blockedWhileActing = unavailableWhileImpersonating.map((operation) => {
  const [method = '', path = ''] = operation.split(' ')
  const pattern = path.replace(/\{[^}]+\}/g, '[^/]+')
  return { method, path: new RegExp(`^${pattern}$`) }
})

export function unavailableWhileActing(method: string, pathname: string): boolean {
  return blockedWhileActing.some((b) => b.method === method && b.path.test(pathname))
}

/** Begins signing in as `person` (the checks are the caller's), audited as the start. */
export function beginActing(db: MockDb, admin: MockUser, person: MockUser, now = Date.now()) {
  db.nextId += 1
  db.audit.push({
    id: `au_${db.nextId}`,
    at: now,
    actorUserId: admin.id,
    actorName: admin.username,
    action: 'auth.impersonation_start',
    message: actingAuditMessages.started,
    args: { actor: admin.username, target: person.username },
    accountId: null,
    targetType: 'user',
    targetId: person.id,
    detail: {},
  })
  db.session.impersonatorId = admin.id
  db.session.userId = person.id
  db.session.actingSince = now
  db.session.lastActiveAt = now
  db.session.elevatedUntil = 0
  db.session.changeReason = 'started'
}
