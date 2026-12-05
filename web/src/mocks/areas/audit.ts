/**
 * Mock handlers: the audit log (docs/api/audit.md). `GET /audit` lists a
 * seeded history (kept in this area's state) and what the other handlers
 * wrote with `kit.audit()` (`db.audit`), newest first, as the server does
 * (crates/icv-server src/routes/activity.rs).
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockAuditEntry, MockDb } from '../db'
import { areaState, type MockKit } from '../kit'

import { past } from './users'

import type { AuditEntry, AuditPage } from '@/api/types'

const minute = 60_000
const hour = 60 * minute

interface Seeded {
  history: MockAuditEntry[]
}

type Draft = Omit<MockAuditEntry, 'id' | 'accountId' | 'targetType' | 'targetId' | 'detail'> & {
  accountId?: string | null
  targetType?: string | null
  targetId?: string | null
  detail?: Record<string, unknown>
  ip?: string | null
}

const ips: Record<string, string> = {
  u_ming: '192.168.1.23',
  u_meiling: '192.168.1.41',
  u_hua: '192.168.1.57',
  u_qiang: '192.168.1.64',
}

/** Who did it, as the server records it. */
function by(userId: string, username: string) {
  return { actorUserId: userId, actorName: username, ip: ips[userId] ?? null }
}
const system = { actorUserId: null, actorName: 'system' }

/**
 * A realistic history: setup, users and accounts added, access given,
 * settings and network changed, tokens and webhooks made, sign-ins (and an
 * attempt from outside that locked a user), oldest first.
 */
function history(now: number): MockAuditEntry[] {
  const drafts: Draft[] = []
  const add = (draft: Draft) => drafts.push(draft)
  const ming = by('u_ming', 'ming')
  const meiling = by('u_meiling', 'meiling')
  const hua = by('u_hua', 'hua')

  add({
    ...system,
    at: new Date(2025, 0, 12, 20, 58).getTime(),
    action: 'setup.complete',
    message: 'First-run setup made {target} the super administrator.',
    args: { target: 'ming' },
    targetType: 'user',
    targetId: 'u_ming',
    ip: '192.168.1.23',
  })
  add({
    ...ming,
    at: new Date(2025, 0, 12, 21, 5).getTime(),
    action: 'account.create',
    message: '{actor} added an iCloud account.',
    args: { actor: 'ming' },
    accountId: 'a_ming',
    detail: { name: "Ming's iCloud" },
  })
  add({
    ...ming,
    at: new Date(2025, 0, 12, 21, 40).getTime(),
    action: 'user.create',
    message: '{actor} added the user {target}.',
    args: { actor: 'ming', target: 'meiling' },
    targetType: 'user',
    targetId: 'u_meiling',
    detail: { username: 'meiling', role: 'user' },
  })
  add({
    ...ming,
    at: new Date(2025, 0, 12, 21, 41).getTime(),
    action: 'user.role',
    message: '{actor} changed the role of {target}.',
    args: { actor: 'ming', target: 'meiling' },
    targetType: 'user',
    targetId: 'u_meiling',
    detail: { role: 'admin' },
  })
  add({
    ...meiling,
    at: new Date(2025, 0, 13, 8, 30).getTime(),
    action: 'user.totp_enable',
    message: '{actor} set up two-step verification.',
    args: { actor: 'meiling' },
    targetType: 'user',
    targetId: 'u_meiling',
  })
  add({
    ...meiling,
    at: new Date(2025, 1, 3, 20, 12).getTime(),
    action: 'account.create',
    message: '{actor} added an iCloud account.',
    args: { actor: 'meiling' },
    accountId: 'a_meiling',
    detail: { name: "Meiling's iCloud" },
  })
  add({
    ...meiling,
    at: new Date(2025, 1, 4, 9, 0).getTime(),
    action: 'access.grant',
    message: '{actor} gave {target} access to an iCloud account.',
    args: { actor: 'meiling', target: 'ming' },
    targetType: 'user',
    targetId: 'u_ming',
    accountId: 'a_meiling',
    detail: { role: 'viewer', previous: null },
  })
  add({
    ...ming,
    at: new Date(2025, 4, 20, 19, 30).getTime(),
    action: 'user.create',
    message: '{actor} added the user {target}.',
    args: { actor: 'ming', target: 'hua' },
    targetType: 'user',
    targetId: 'u_hua',
    detail: { username: 'hua', role: 'user' },
  })
  add({
    ...meiling,
    at: new Date(2025, 4, 20, 20, 5).getTime(),
    action: 'account.create',
    message: '{actor} added an iCloud account.',
    args: { actor: 'meiling' },
    accountId: 'a_dad',
    detail: { name: "Dad's iCloud" },
  })
  add({
    ...meiling,
    at: past(12, 19, 20, now),
    action: 'user.create',
    message: '{actor} added the user {target}.',
    args: { actor: 'meiling', target: 'qiang' },
    targetType: 'user',
    targetId: 'u_qiang',
    detail: { username: 'qiang', role: 'user' },
  })
  add({
    ...system,
    at: past(9, 4, 10, now),
    action: 'network.certificate_reloaded',
    message: 'The service loaded a renewed HTTPS certificate.',
    args: {},
    detail: { not_after: '2027-02-21T00:00:00Z', fingerprint: '6F:3A:9C:41:…:B2:07' },
    ip: null,
  })
  add({
    ...meiling,
    at: past(8, 20, 40, now),
    action: 'user.password_reset',
    message: '{actor} set a new password for {target}.',
    args: { actor: 'meiling', target: 'hua' },
    targetType: 'user',
    targetId: 'u_hua',
  })
  add({
    ...hua,
    at: past(8, 21, 2, now),
    action: 'user.password_change',
    message: '{actor} changed their password.',
    args: { actor: 'hua' },
    targetType: 'user',
    targetId: 'u_hua',
  })
  // Someone outside guessed Qiang's password until sign-in locked.
  for (const [index, minuteOfHour] of [2, 2, 3, 3, 4].entries()) {
    add({
      ...system,
      at: past(6, 23, minuteOfHour, now) + index * 1000,
      action: 'auth.sign_in_failed',
      message: 'A sign-in as {target} failed.',
      args: { target: 'qiang' },
      detail: { username: 'qiang' },
      ip: '203.0.113.50',
    })
  }
  add({
    ...system,
    at: past(6, 23, 4, now) + 9000,
    action: 'auth.locked',
    message: 'Signing in as {target} was locked after too many failed attempts.',
    args: { target: 'qiang' },
    targetType: 'user',
    targetId: 'u_qiang',
    ip: '203.0.113.50',
  })
  add({
    ...ming,
    at: past(3, 20, 0, now),
    action: 'token.create',
    message: '{actor} created an API token.',
    args: { actor: 'ming' },
    targetType: 'token',
    targetId: 'tk_2',
    detail: {
      name: 'Family frame',
      scopes: ['catalog:read', 'files:read'],
      accounts: ['a_ming'],
      namespace: null,
    },
  })
  add({
    ...ming,
    at: past(30, 20, 5, now),
    action: 'integration.create',
    message: '{actor}: {action}.',
    args: { actor: 'ming', action: 'integration.create' },
    targetType: 'integration',
    targetId: 'wh_2',
    detail: {
      name: 'Family frame',
      url: 'https://frame.example.com/api/vault',
      accounts: ['a_ming'],
    },
  })
  add({
    ...ming,
    at: past(5, 10, 15, now),
    action: 'settings.update',
    message: '{actor} changed the setting {setting}.',
    args: { actor: 'ming', setting: 'updates' },
    detail: { key: 'updates' },
  })
  add({
    ...ming,
    at: past(4, 21, 30, now),
    action: 'token.create',
    message: '{actor} created an API token.',
    args: { actor: 'ming' },
    targetType: 'token',
    targetId: 'tk_1',
    detail: {
      name: 'Scene tags',
      scopes: ['catalog:read', 'files:read', 'annotations:write'],
      accounts: ['a_ming', 'a_meiling'],
      namespace: 'scene-tags',
    },
  })
  add({
    ...ming,
    at: past(4, 21, 34, now),
    action: 'integration.create',
    message: '{actor}: {action}.',
    args: { actor: 'ming', action: 'integration.create' },
    targetType: 'integration',
    targetId: 'wh_1',
    detail: {
      name: 'Scene tagging service',
      url: 'https://tagger.home.example.com/hooks/vault',
      accounts: ['a_ming', 'a_meiling'],
    },
  })
  add({
    ...ming,
    at: past(3, 22, 10, now),
    action: 'network.apply',
    message: '{actor} applied new network settings.',
    args: { actor: 'ming' },
    detail: { http_port: 8080, https_port: 8443, redirect: true },
  })
  add({
    ...ming,
    at: past(2, 21, 15, now),
    action: 'access.grant',
    message: '{actor} gave {target} access to an iCloud account.',
    args: { actor: 'ming', target: 'meiling' },
    targetType: 'user',
    targetId: 'u_meiling',
    accountId: 'a_ming',
    detail: { role: 'viewer', previous: null },
  })
  add({
    ...ming,
    at: past(1, 21, 0, now),
    action: 'auth.elevate',
    message: '{actor} confirmed their password.',
    args: { actor: 'ming' },
    targetType: 'user',
    targetId: 'u_ming',
  })
  // A week of sign-ins.
  for (let daysAgo = 7; daysAgo >= 1; daysAgo -= 1) {
    add({
      ...meiling,
      at: past(daysAgo, 7, 40 + daysAgo, now),
      action: 'auth.sign_in',
      message: '{actor} signed in.',
      args: { actor: 'meiling' },
      targetType: 'user',
      targetId: 'u_meiling',
      detail: { second_factor: 'totp' },
    })
    add({
      ...ming,
      at: past(daysAgo, 8, 50 + daysAgo, now),
      action: 'auth.sign_in',
      message: '{actor} signed in.',
      args: { actor: 'ming' },
      targetType: 'user',
      targetId: 'u_ming',
      detail: { second_factor: null },
    })
    if (daysAgo % 2 === 1) {
      add({
        ...hua,
        at: past(daysAgo, 22, 10 + daysAgo, now),
        action: 'auth.sign_in',
        message: '{actor} signed in.',
        args: { actor: 'hua' },
        targetType: 'user',
        targetId: 'u_hua',
        detail: { second_factor: null },
      })
      add({
        ...hua,
        at: past(daysAgo, 22, 40, now),
        action: 'auth.sign_out',
        message: '{actor} signed out.',
        args: { actor: 'hua' },
        targetType: 'user',
        targetId: 'u_hua',
      })
    }
  }
  add({
    ...hua,
    at: past(0, 2, 30, now),
    action: 'auth.sign_in',
    message: '{actor} signed in.',
    args: { actor: 'hua' },
    targetType: 'user',
    targetId: 'u_hua',
    detail: { second_factor: null },
  })
  add({
    ...hua,
    at: past(0, 2, 38, now),
    action: 'account.create',
    message: '{actor} added an iCloud account.',
    args: { actor: 'hua' },
    accountId: 'a_hua',
    detail: { name: "Hua's iCloud" },
  })
  add({
    ...meiling,
    at: now - 2 * hour,
    action: 'auth.sign_in',
    message: '{actor} signed in.',
    args: { actor: 'meiling' },
    targetType: 'user',
    targetId: 'u_meiling',
    detail: { second_factor: 'totp' },
  })
  add({
    ...ming,
    at: now - 30 * minute,
    action: 'token.create',
    message: '{actor} created an API token.',
    args: { actor: 'ming' },
    targetType: 'token',
    targetId: 'tk_3',
    detail: {
      name: 'Face detection',
      scopes: ['catalog:read', 'files:read', 'annotations:write'],
      accounts: ['a_ming'],
      namespace: 'face-detection',
    },
  })
  add({
    ...ming,
    at: now - 40 * minute,
    action: 'auth.sign_in',
    message: '{actor} signed in.',
    args: { actor: 'ming' },
    targetType: 'user',
    targetId: 'u_ming',
    detail: { second_factor: null },
  })
  // Ming signed in as Hua yesterday evening, and it ended after an hour without activity.
  const huaSince = past(1, 19, 58, now)
  add({
    ...ming,
    at: huaSince,
    action: 'auth.impersonation_start',
    message: '{actor} signed in as {target}.',
    args: { actor: 'ming', target: 'hua' },
    targetType: 'user',
    targetId: 'u_hua',
  })
  add({
    ...ming,
    actingAsUserId: 'u_hua',
    actingAsName: 'hua',
    at: past(1, 20, 7, now),
    action: 'account.sign_in',
    message: '{actor} signed in to Apple for an iCloud account.',
    args: { actor: 'ming' },
    accountId: 'a_hua',
  })
  add({
    ...ming,
    at: past(1, 21, 12, now),
    action: 'auth.impersonation_end',
    message: '{actor} stopped signing in as {target} after {minutes} minutes without activity.',
    args: { actor: 'ming', target: 'hua', minutes: 60 },
    targetType: 'user',
    targetId: 'u_hua',
    detail: { reason: 'idle', minutes: 60, since: huaSince },
  })
  // This morning Ming signed in as Meiling for 23 minutes, and went back himself.
  const meilingSince = Math.min(past(0, 10, 18, now), now - 3 * hour)
  add({
    ...ming,
    at: meilingSince,
    action: 'auth.impersonation_start',
    message: '{actor} signed in as {target}.',
    args: { actor: 'ming', target: 'meiling' },
    targetType: 'user',
    targetId: 'u_meiling',
  })
  add({
    ...ming,
    actingAsUserId: 'u_meiling',
    actingAsName: 'meiling',
    at: meilingSince + 4 * minute,
    action: 'assets.trash',
    message: '{actor} removed {count} items of {account} from the vault.',
    args: { actor: 'ming', count: 3, account: "Meiling's iCloud" },
    accountId: 'a_meiling',
    detail: { count: 3 },
  })
  add({
    ...ming,
    actingAsUserId: 'u_meiling',
    actingAsName: 'meiling',
    at: meilingSince + 11 * minute,
    action: 'account.sign_in',
    message: '{actor} signed in to Apple for an iCloud account.',
    args: { actor: 'ming' },
    accountId: 'a_meiling',
  })
  add({
    ...ming,
    at: meilingSince + 23 * minute,
    action: 'auth.impersonation_end',
    message: '{actor} stopped signing in as {target}.',
    args: { actor: 'ming', target: 'meiling' },
    targetType: 'user',
    targetId: 'u_meiling',
    detail: { reason: 'stopped', since: meilingSince },
  })
  // Meiling let Ming see Hua's iCloud (the users area's grant).
  add({
    ...meiling,
    at: past(0, 1, 40, now),
    action: 'access.grant',
    message: '{actor} gave {target} access to an iCloud account.',
    args: { actor: 'meiling', target: 'ming' },
    accountId: 'a_hua',
    targetType: 'user',
    targetId: 'u_ming',
    detail: { files: false },
  })
  return drafts
    .sort((a, b) => a.at - b.at)
    .map((draft, index) => ({
      accountId: null,
      targetType: null,
      targetId: null,
      detail: {},
      ...draft,
      id: `au_${index + 1}`,
    }))
}

function auditState(db: MockDb): Seeded {
  return areaState(db, 'audit', () => ({ history: history(Date.now()) }))
}

/** The whole log: the seeded history and what happened since, oldest first. */
export function auditEntries(db: MockDb): MockAuditEntry[] {
  if (db.users.length === 0) return [...db.audit]
  return [...auditState(db).history, ...db.audit]
}

/** Older mock areas wrote the viewer changes under other names; the server's are these. */
const serverAction: Record<string, string> = {
  'account.viewer_grant': 'access.grant',
  'account.viewer_self_grant': 'access.self_grant',
  'account.viewer_revoke': 'access.revoke',
}

/** The beginning and end of signing in as someone. */
function isActingMark(action: string): boolean {
  return action === 'auth.impersonation_start' || action === 'auth.impersonation_end'
}

function sequence(id: string): number {
  return Number(/(\d+)$/.exec(id)?.[1] ?? 0)
}

/** Whether an action matches the filter: actions, comma-separated, each exact or a `prefix.*`. */
export function matchesAction(action: string, filter: string): boolean {
  return filter
    .split(',')
    .map((part) => part.trim())
    .filter(Boolean)
    .some((part) => (part.endsWith('.*') ? action.startsWith(part.slice(0, -1)) : action === part))
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit

  function view(db: MockDb, entry: MockAuditEntry & { ip?: string | null }): AuditEntry {
    const actor = entry.actorUserId ? db.users.find((u) => u.id === entry.actorUserId) : undefined
    return {
      id: entry.id,
      at: new Date(entry.at).toISOString(),
      actorUserId: entry.actorUserId,
      actorTokenId: null,
      // The server records the user name (`system` for the service).
      actorName: actor?.username ?? entry.actorName ?? 'system',
      actingAsUserId: entry.actingAsUserId ?? null,
      actingAsName: entry.actingAsName ?? null,
      action: serverAction[entry.action] ?? entry.action,
      targetType: entry.targetType,
      targetId: entry.targetId,
      accountId: entry.accountId,
      ip: entry.ip ?? (entry.actorUserId ? (ips[entry.actorUserId] ?? '192.168.1.80') : null),
      detail: entry.detail,
      message: entry.message,
      args: entry.args,
    }
  }

  return [
    http.get(
      `${base}/audit`,
      route(({ request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        if (!kit.isAdmin(user)) return kit.problem(403, 'auth.forbidden')
        const params = new URL(request.url).searchParams
        const account = params.get('account')
        const actor = params.get('actor')
        const actingAsParam = params.get('actingAs')
        const person = params.get('person')
        const acting = params.get('acting')
        if (acting !== null && acting !== 'true' && acting !== 'false') {
          return kit.problem(422, 'validation.failed')
        }
        const action = params.get('action')
        const since = params.get('since')
        const before = params.get('before')
        const limit = Math.min(500, Math.max(1, Number(params.get('limit') ?? 100) || 100))
        const sinceMs = since ? Date.parse(since) : null
        const all = [...auditState(db).history, ...db.audit]
          .map((entry) => view(db, entry))
          .sort((a, b) => sequence(b.id) - sequence(a.id))
        const items = all
          .filter((e) => !account || e.accountId === account)
          .filter((e) => !actor || e.actorUserId === actor)
          .filter((e) => !actingAsParam || e.actingAsUserId === actingAsParam)
          .filter(
            (e) =>
              !person ||
              e.actorUserId === person ||
              e.actingAsUserId === person ||
              (isActingMark(e.action) && e.targetId === person),
          )
          .filter(
            (e) =>
              acting === null ||
              (acting === 'true') === (e.actingAsName !== null || isActingMark(e.action)),
          )
          .filter((e) => !action || matchesAction(e.action, action))
          .filter((e) => sinceMs === null || Date.parse(e.at) >= sinceMs)
          .filter((e) => !before || sequence(e.id) < sequence(before))
          .slice(0, limit)
        const last = items.at(-1)
        return HttpResponse.json<AuditPage>({
          items,
          nextBefore: items.length === limit && last ? last.id : null,
        })
      }),
    ),
  ]
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** No history before now (only what happens next is logged). */
  'audit-empty': (db) => {
    db.areas.audit = { history: [] } satisfies Seeded
  },
}
