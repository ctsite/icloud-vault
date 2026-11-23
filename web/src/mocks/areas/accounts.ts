/**
 * Mock handlers: iCloud accounts in detail, sync control, sync history and
 * failures, viewers (docs/api/accounts.md). The list (`GET /accounts`) is in
 * the core, ../handlers.ts.
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import { runState } from '../accounts-seed'
import type { MockAccount, MockDb, MockUser } from '../db'
import { nextScheduled, progressBody } from '../sync-sim'
import type { MockKit } from '../kit'

import { accountMessages } from '@/api/model/accounts'
import type { AccountDetail, Message, SyncFailureList, SyncRun, SyncRunList } from '@/api/types'

const minute = 60_000

/** The account a user may open: administrators any, the owner and viewers theirs. */
function findFor(kit: MockKit, db: MockDb, user: MockUser, id: string): MockAccount | null {
  const account = db.accounts.find((a) => a.id === id)
  if (!account) return null
  if (kit.isAdmin(user) || account.ownerId === user.id || account.viewerIds.includes(user.id)) {
    return account
  }
  return null
}

/** Administrators manage every account; the owner manages their own. */
function canManage(kit: MockKit, user: MockUser, account: MockAccount): boolean {
  return kit.isAdmin(user) || account.ownerId === user.id
}

export function detailBody(
  kit: MockKit,
  db: MockDb,
  user: MockUser,
  account: MockAccount,
): AccountDetail {
  const list = kit.accountSummary(db, user, account)
  const d = account.detail
  const owner = db.users.find((u) => u.id === account.ownerId)
  const root = db.roots.find((r) => d.backupPath.startsWith(`${r.path}/`))
  const freeSpaceReason: Message | null =
    account.ownerId !== user.id
      ? {
          code: 'free_space.not_owner',
          message: accountMessages.notOwner,
          args: { owner: owner?.displayName ?? '' },
        }
      : d.policy.mode === 'mirror'
        ? { code: 'free_space.mirror_mode', message: accountMessages.mirrorMode, args: {} }
        : account.status === 'disabled'
          ? { code: 'free_space.account_disabled', message: accountMessages.disabled, args: {} }
          : account.status === 'needs_reauth'
            ? { code: 'free_space.needs_reauth', message: accountMessages.needsReauth, args: {} }
            : null
  return {
    ...list,
    statusDetail: d.statusDetail,
    createdAt: new Date(d.createdAt).toISOString(),
    policy: d.policy,
    schedule: d.schedule,
    versions: d.versions,
    filters: d.filters,
    signIn: {
      state: account.status === 'needs_reauth' ? 'expired' : 'valid',
      trustExpiresAt: account.status === 'needs_reauth' ? null : kit.iso(d.trustExpiresAt),
      passwordStored: d.passwordStored,
      realm: d.realm,
    },
    backupFolder: {
      path: d.backupPath,
      usedBytes: d.usedBytes,
      freeBytes: root?.freeBytes ?? 0,
      template: d.template,
    },
    vault: { freedBytes: d.freedBytes, onlyInVaultCount: d.onlyInVaultCount },
    freeSpace: { allowed: freeSpaceReason === null, reason: freeSpaceReason },
    held: d.held
      ? {
          count: d.held.count,
          heldAt: new Date(d.held.heldAt).toISOString(),
          usualPerDay: d.held.usualPerDay,
          notified: [owner, ...db.users.filter((u) => kit.isAdmin(u) && u.id !== owner?.id)]
            .filter((u): u is MockUser => !!u)
            .slice(0, 1)
            .map(kit.summary),
        }
      : null,
    canManage: canManage(kit, user, account),
  }
}

function runBody(kit: MockKit, db: MockDb, run: MockAccount['detail']['runs'][number]): SyncRun {
  const starter = run.startedById ? db.users.find((u) => u.id === run.startedById) : undefined
  return {
    id: run.id,
    kind: run.kind,
    cause: run.cause,
    status: run.status,
    startedAt: new Date(run.startedAt).toISOString(),
    finishedAt: kit.iso(run.finishedAt),
    startedBy: starter ? kit.summary(starter) : null,
    counts: {
      added: run.added,
      updated: run.updated,
      leftIcloud: run.leftIcloud,
      failed: run.failed,
    },
    error: run.error,
  }
}

function conflict(kit: MockKit, code: string, message: string, args = {}) {
  return kit.problem(409, code, { message, args })
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit

  /** Common start of a request about one account: signed in, allowed to see it. */
  function load(params: Record<string, string | readonly string[] | undefined>) {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    const account = findFor(kit, db, user, String(params.id))
    if (!account) return { error: kit.problem(404, 'not_found') }
    return { db, user, account }
  }

  function changed(_db: MockDb, account: MockAccount) {
    kit.publish('account.updated', { accountId: account.id }, 'everyone')
  }

  return [
    http.get(
      `${base}/accounts/:id`,
      route(({ params }) => {
        const found = load(params)
        if ('error' in found) return found.error
        return HttpResponse.json(detailBody(kit, found.db, found.user, found.account))
      }),
    ),

    http.get(
      `${base}/accounts/:id/runs`,
      route(({ params, request }) => {
        const found = load(params)
        if ('error' in found) return found.error
        const url = new URL(request.url)
        const limit = Math.min(100, Number(url.searchParams.get('limit') ?? 20) || 20)
        const before = url.searchParams.get('before')
        const runs = found.account.detail.runs
        const start = before ? runs.findIndex((r) => r.id === before) + 1 : 0
        const page = runs.slice(start, start + limit)
        const body: SyncRunList = {
          items: page.map((run) => runBody(kit, found.db, run)),
          next: start + limit < runs.length ? (page.at(-1)?.id ?? null) : null,
        }
        return HttpResponse.json(body)
      }),
    ),

    http.get(
      `${base}/accounts/:id/failures`,
      route(({ params }) => {
        const found = load(params)
        if ('error' in found) return found.error
        const body: SyncFailureList = {
          items: found.account.detail.failures.map((f) => ({
            id: f.id,
            runId: f.runId,
            fileName: f.fileName,
            stage: f.stage,
            reason: f.reason,
            retryable: f.retryable,
            createdAt: new Date(f.createdAt).toISOString(),
          })),
        }
        return HttpResponse.json(body)
      }),
    ),

    // Start a sync now.
    http.post(
      `${base}/accounts/:id/sync`,
      route(({ params }) => {
        const found = load(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        if (!canManage(kit, user, account)) return kit.problem(403, 'auth.forbidden')
        if (account.detail.run) {
          return conflict(kit, 'sync.already_running', accountMessages.alreadyRunning)
        }
        if (account.status === 'needs_reauth') {
          return conflict(kit, 'account.needs_reauth', accountMessages.needsReauth)
        }
        if (account.status === 'disabled') {
          return conflict(kit, 'account.disabled', accountMessages.disabled)
        }
        const now = Date.now()
        db.nextId += 1
        account.detail.run = {
          id: `r_${db.nextId}`,
          kind: 'incremental',
          cause: 'manual',
          startedAt: now,
          startedById: user.id,
          listingMs: 4_000,
          total: 50,
          doneAtStart: 0,
          progressFrom: now + 4_000,
          filesPerSecond: 50 / 75,
          bytesPerFile: 10_200_000,
          organizingMs: 3_000,
          previewsMs: 4_000,
          pausedAt: null,
          pausedMs: 0,
          fileStem: 'IMG_50',
        }
        account.status = 'syncing'
        account.statusSince = now
        account.detail.statusDetail = null
        changed(db, account)
        return HttpResponse.json(progressBody(db, account, now), { status: 202 })
      }),
    ),

    ...(['pause', 'resume', 'cancel'] as const).map((action) =>
      http.post(
        `${base}/accounts/:id/sync/${action}`,
        route(({ params }) => {
          const found = load(params)
          if ('error' in found) return found.error
          const { db, user, account } = found
          if (!canManage(kit, user, account)) return kit.problem(403, 'auth.forbidden')
          const run = account.detail.run
          if (!run) return conflict(kit, 'sync.not_running', accountMessages.notRunning)
          const now = Date.now()
          if (action === 'pause' && run.pausedAt === null) run.pausedAt = now
          if (action === 'resume' && run.pausedAt !== null) {
            run.pausedMs += now - run.pausedAt
            run.pausedAt = null
          }
          if (action === 'cancel') {
            const state = runState(run, now)
            account.detail.runs.unshift({
              id: run.id,
              kind: run.kind,
              cause: run.cause,
              status: 'cancelled',
              startedAt: run.startedAt,
              finishedAt: now,
              startedById: run.startedById,
              added: Math.max(0, state.done - run.doneAtStart),
              updated: 0,
              leftIcloud: 0,
              failed: 0,
              error: null,
            })
            account.detail.run = null
            account.status = account.lastSuccessAt ? 'ok' : 'new'
            account.statusSince = now
            account.nextRunAt = nextScheduled(account, now)
            changed(db, account)
            return new HttpResponse(null, { status: 204 })
          }
          changed(db, account)
          return HttpResponse.json(progressBody(db, account, now))
        }),
      ),
    ),

    // Who can see the account: add or remove a viewer.
    http.put(
      `${base}/accounts/:id/viewers/:userId`,
      route(({ params }) => {
        const found = load(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        if (!canManage(kit, user, account)) return kit.problem(403, 'auth.forbidden')
        const viewer = db.users.find((u) => u.id === params.userId)
        if (!viewer) return kit.problem(404, 'not_found')
        if (viewer.id === account.ownerId) {
          return conflict(kit, 'account.owner_is_not_viewer', accountMessages.ownerIsNotViewer)
        }
        if (!account.viewerIds.includes(viewer.id)) {
          account.viewerIds.push(viewer.id)
          kit.audit(db, {
            actor: user,
            action: viewer.id === user.id ? 'account.viewer_self_grant' : 'account.viewer_grant',
            message:
              viewer.id === user.id
                ? '{actor} gave themself access to an iCloud account.'
                : '{actor} gave {target} access to an iCloud account.',
            args: { actor: user.displayName, target: viewer.displayName },
            accountId: account.id,
            targetType: 'user',
            targetId: viewer.id,
          })
          changed(db, account)
        }
        return HttpResponse.json(detailBody(kit, db, user, account))
      }),
    ),

    http.delete(
      `${base}/accounts/:id/viewers/:userId`,
      route(({ params }) => {
        const found = load(params)
        if ('error' in found) return found.error
        const { db, user, account } = found
        if (!canManage(kit, user, account)) return kit.problem(403, 'auth.forbidden')
        const viewer = db.users.find((u) => u.id === params.userId)
        if (!viewer || !account.viewerIds.includes(viewer.id)) {
          return kit.problem(404, 'not_found')
        }
        account.viewerIds = account.viewerIds.filter((id) => id !== viewer.id)
        kit.audit(db, {
          actor: user,
          action: 'account.viewer_revoke',
          message: '{actor} removed the access of {target} to an iCloud account.',
          args: { actor: user.displayName, target: viewer.displayName },
          accountId: account.id,
          targetType: 'user',
          targetId: viewer.id,
        })
        changed(db, account)
        return HttpResponse.json(detailBody(kit, db, user, account))
      }),
    ),
  ]
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** Ming's iCloud in mirror mode, holding back 1,240 deletions found this morning. */
  'held-deletions': (db) => {
    const account = db.accounts.find((a) => a.id === 'a_ming')
    if (!account) return
    const today = new Date()
    account.detail.policy = { mode: 'mirror', mirrorAfterDays: 7, trashDays: 30 }
    account.detail.held = {
      count: 1_240,
      heldAt: new Date(today.getFullYear(), today.getMonth(), today.getDate(), 3, 8).getTime(),
      usualPerDay: 20,
    }
  },
  /** A manual sync of Ming's iCloud, started a minute ago (31 of 50 downloaded). */
  'ming-syncing': (db) => {
    const account = db.accounts.find((a) => a.id === 'a_ming')
    if (!account) return
    const now = Date.now()
    account.status = 'syncing'
    account.statusSince = now - minute
    account.detail.run = {
      id: 'r_m6',
      kind: 'incremental',
      cause: 'manual',
      startedAt: now - 47_000,
      startedById: 'u_ming',
      listingMs: 0,
      total: 50,
      doneAtStart: 31,
      progressFrom: now,
      filesPerSecond: 19 / 70,
      bytesPerFile: 25_000_000,
      organizingMs: 3_000,
      previewsMs: 4_000,
      pausedAt: null,
      pausedMs: 0,
      fileStem: 'IMG_50',
    }
  },
}
