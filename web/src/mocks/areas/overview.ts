/** Mock handlers: the administration overview, storage and recent activity (docs/api/overview.md). */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockDb } from '../db'
import type { MockKit } from '../kit'

import { auditEntries } from './audit'

import { activityMessages } from '@/api/model/overview'
import type { ActivityItem, StorageSummary } from '@/api/types'

function storage(db: MockDb): StorageSummary {
  return {
    roots: db.roots.map((root) => ({
      path: root.path,
      totalBytes: root.totalBytes,
      freeBytes: root.freeBytes,
      accounts: db.accounts
        .filter((a) => a.detail.backupPath.startsWith(`${root.path}/`))
        .map((a) => ({
          id: a.id,
          name: a.name,
          usedBytes: a.detail.usedBytes,
          disabled: a.status === 'disabled',
        })),
    })),
    cache: db.cache,
  }
}

/** Recent activity: finished and started syncs, failures, and people's changes to access. */
function activity(db: MockDb): ActivityItem[] {
  const items: ActivityItem[] = []
  for (const account of db.accounts) {
    const run = account.detail.run
    if (run && !account.lastSuccessAt) {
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
      if (record.status === 'cancelled') continue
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
        args: { account: account.name, added: record.added, updated: record.updated },
        accountId: account.id,
      })
    }
  }
  // People's names, as the website shows them (the log records user names).
  const shown = (name: unknown): string => {
    const text = typeof name === 'string' ? name : ''
    return db.users.find((u) => u.username === text)?.displayName ?? text
  }
  for (const entry of auditEntries(db)) {
    if (entry.action !== 'access.grant' && entry.action !== 'access.self_grant') {
      continue
    }
    const account = db.accounts.find((a) => a.id === entry.accountId)
    items.push({
      id: entry.id,
      at: new Date(entry.at).toISOString(),
      tone: 'neutral',
      message: activityMessages.viewerAdded,
      args: {
        actor: shown(entry.args.actor ?? entry.actorName),
        target: shown(entry.args.target),
        account: account?.name ?? '',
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
export const tweaks: Record<string, (db: MockDb) => void> = {}
