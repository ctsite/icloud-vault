/** Mock handlers: the administration overview, storage and recent activity (docs/api/overview.md). */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockDb } from '../db'
import type { MockKit } from '../kit'

import { auditEntries } from './audit'
import { filesBytes, filesFolderOf } from './files'

import { activityMessages } from '@/api/model/overview'
import type { ActivityItem, StorageSummary } from '@/api/types'

function storage(db: MockDb): StorageSummary {
  const under = (root: string, folder: string | null) => folder?.startsWith(`${root}/`) === true
  const roots = db.roots.map((root) => ({
    path: root.path,
    totalBytes: root.totalBytes,
    freeBytes: root.freeBytes,
    accounts: db.accounts
      .map((a) => {
        // Each folder counts under the root it lies in.
        const photosBytes = under(root.path, a.detail.backupPath) ? a.detail.usedBytes : 0
        const files = under(root.path, filesFolderOf(db, a)) ? filesBytes(db, a) : 0
        return {
          id: a.id,
          name: a.name,
          usedBytes: photosBytes + files,
          photosBytes,
          filesBytes: files,
          disabled: a.status === 'disabled',
          here: photosBytes > 0 || under(root.path, a.detail.backupPath) || files > 0,
        }
      })
      .filter((a) => a.here)
      .map(({ here: _here, ...a }) => a)
      .sort((a, b) => b.usedBytes - a.usedBytes),
  }))
  const sum = (key: 'photosBytes' | 'filesBytes') =>
    roots.reduce((s, r) => s + r.accounts.reduce((t, a) => t + a[key], 0), 0)
  return {
    roots,
    cache: db.cache,
    totals: {
      photosBytes: sum('photosBytes'),
      filesBytes: sum('filesBytes'),
      cacheBytes: db.cache.usedBytes,
    },
  }
}

/**
 * Recent activity, as the server lists it: finished and failed syncs (not
 * dry runs, not cancelled or interrupted ones), a first sync while it runs,
 * and viewers added by someone else (`access.grant` with the viewer role),
 * naming people by user name.
 */
function activity(db: MockDb): ActivityItem[] {
  const items: ActivityItem[] = []
  for (const account of db.accounts) {
    const run = account.detail.run
    if (run && run.kind !== 'dry_run' && !account.lastSuccessAt) {
      items.push({
        id: `act_${run.id}_start`,
        at: new Date(run.startedAt).toISOString(),
        tone: 'sync',
        message: activityMessages.syncStarted,
        args: { account: account.name },
        accountId: account.id,
      })
    }
    for (const record of account.detail.runs.slice(0, 2)) {
      if (record.kind === 'dry_run') continue
      if (record.status !== 'succeeded' && record.status !== 'failed') continue
      const failed = record.status === 'failed'
      items.push({
        id: `act_${record.id}`,
        at: new Date(record.finishedAt ?? record.startedAt).toISOString(),
        tone: failed ? 'err' : 'ok',
        message: failed
          ? record.error?.code === 'sync.disk_full'
            ? activityMessages.syncFailedDiskFull
            : activityMessages.syncFailed
          : activityMessages.syncCompleted,
        args: failed
          ? { account: account.name }
          : { account: account.name, added: record.added, updated: record.updated },
        accountId: account.id,
      })
    }
  }
  // The log records display names in its arguments; the server names people by user name.
  const username = (name: unknown): string => {
    const text = typeof name === 'string' ? name : ''
    return db.users.find((u) => u.displayName === text || u.username === text)?.username ?? text
  }
  for (const entry of auditEntries(db)) {
    if (entry.action !== 'access.grant') continue
    const role = (entry.detail as { role?: unknown } | null)?.role
    if (role !== undefined && role !== 'viewer') continue
    const account = db.accounts.find((a) => a.id === entry.accountId)
    // Grants on an account that is gone are not news any more.
    if (!account) continue
    items.push({
      id: entry.id,
      at: new Date(entry.at).toISOString(),
      tone: 'neutral',
      message: activityMessages.viewerAdded,
      args: {
        actor: username(entry.args.actor ?? entry.actorName),
        target: username(entry.args.target),
        account: account.name,
      },
      accountId: entry.accountId,
    })
  }
  return items.sort((a, b) => b.at.localeCompare(a.at))
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit
  const adminOnly = () => {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    if (!kit.isAdmin(user)) return { error: kit.problem(403, 'auth.forbidden') }
    return { db }
  }
  return [
    http.get(
      `${base}/storage`,
      route(() => {
        const found = adminOnly()
        if ('error' in found) return found.error
        return HttpResponse.json(storage(found.db))
      }),
    ),
    http.get(
      `${base}/activity`,
      route(({ request }) => {
        const found = adminOnly()
        if ('error' in found) return found.error
        const limit = Math.min(
          50,
          Number(new URL(request.url).searchParams.get('limit') ?? 10) || 10,
        )
        return HttpResponse.json({ items: activity(found.db).slice(0, limit) })
      }),
    ),
  ]
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=admin&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /** Every account backs up as it should: nothing needs attention. */
  'all-well': (db) => {
    for (const account of db.accounts) {
      account.status = 'ok'
      account.detail.statusDetail = null
      account.detail.run = null
    }
    db.notifications = db.notifications.filter((n) => !n.needsAction)
  },
  /**
   * Meiling's iCloud needs sign-in, but no notification asks for it (it
   * stopped before any administrator existed): only `GET /attention` says so.
   */
  'reauth-unnoticed': (db) => {
    db.notifications = db.notifications.filter(
      (n) => !(n.accountId === 'a_meiling' && n.kind === 'account.needs_reauth'),
    )
  },
}
