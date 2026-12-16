/**
 * Mock handlers: removing photos from the vault and the vault's trash
 * (docs/api/trash.md). Removing puts items in the trash; nothing changes in
 * iCloud. Restoring brings them back; purging (now, emptying the trash, or
 * at the end of the trash period) deletes them from the NAS for good. Who
 * may do any of it: the account's owner only.
 *
 * The figures the other pages show follow the library state: an account's
 * item count and vault-only count drop when its items go to the trash and
 * come back when they are restored (`moveFigures`), and the vault summary
 * counts the trash from the library state (`vaultSummary`).
 */
import { http, HttpResponse, type HttpHandler } from 'msw'

import type { MockAccount, MockDb, MockUser } from '../db'
import { publish } from '../events'
import type { AuditInput, MockKit } from '../kit'
import { dayNumber, localEpoch, type GeneratedItem } from '../library/generate'
import { accountOfId, parseSharedId } from '../library/shared-albums'

import { vaultHealth } from './backup-health'
import { vaultFiles } from './files'
import { vaultSpace } from './storage'

import {
  cachedDay,
  findItem,
  itemById,
  libraryState,
  specOf,
  touch,
  type LibraryState,
  type TrashEntry,
} from './library'

import {
  libraryMessages,
  trashAuditMessages,
  trashMessages,
  type PurgeResult,
  type RemoveResult,
  type RestoreResult,
  type VaultSummary,
} from '@/api/types'

const dayMs = 86_400_000

/** The instance's trash period, in days (every account's policy carries it). */
export const instanceTrashDays = 30

/** Who may remove, restore and clear an account's photos: its owner only. */
export function mayChange(user: MockUser, account: MockAccount): boolean {
  return account.ownerId === user.id
}

function accountOf(db: MockDb, accountId: string): MockAccount | undefined {
  return db.accounts.find((a) => a.id === accountId)
}

/** A generated item by id, whatever its area (shared albums' items too). */
function itemOf(db: MockDb, state: LibraryState, id: string): GeneratedItem | null {
  return itemById(db, state, id)
}

/**
 * Keeps the account's figures in step when an item leaves the library for
 * the trash (`-1`) or comes back (`+1`): its item count (the library and
 * hidden, not the trash) and, for items no longer in iCloud, its vault-only
 * count (the catalog counts neither in the trash).
 */
function moveFigures(db: MockDb, item: GeneratedItem, step: 1 | -1): void {
  // A shared album's items are not in the account's figures.
  if (parseSharedId(item.id)) return
  const account = accountOf(db, item.accountId)
  if (!account) return
  account.itemCount = Math.max(0, account.itemCount + step)
  if (!item.inIcloud) {
    account.detail.onlyInVaultCount = Math.max(0, account.detail.onlyInVaultCount + step)
  }
}

/** Items in the trash per account, as the trash lists them (hidden ones only with the password confirmed). */
function trashCounts(db: MockDb, state: LibraryState): Map<string, number> {
  const open = db.session.elevatedUntil > Date.now()
  const counts = new Map<string, number>()
  for (const id of Object.keys(state.trashed)) {
    const accountId = accountOfId(id)
    if (!accountId) continue
    if (!open && itemOf(db, state, id)?.hidden) continue
    counts.set(accountId, (counts.get(accountId) ?? 0) + 1)
  }
  return counts
}

/**
 * `GET /vault/summary`: of the accounts the user owns, the space freed in
 * iCloud (kept by the free-space area), the photos kept only in the vault
 * (the accounts' own figures) and the items in the trash (counted from the
 * library), with the instance's trash period; the backup health and the
 * disks of the accounts the user sees.
 */
export function vaultSummary(db: MockDb, user: MockUser): VaultSummary {
  const owned = db.accounts.filter((a) => a.ownerId === user.id)
  const trash = owned.length ? trashCounts(db, libraryState(db)) : new Map<string, number>()
  const space = vaultSpace(db, user)
  return {
    freedBytes: db.vault[user.id]?.freedBytes ?? 0,
    onlyInVaultCount: owned.reduce((sum, a) => sum + a.detail.onlyInVaultCount, 0),
    trashCount: owned.reduce((sum, a) => sum + (trash.get(a.id) ?? 0), 0),
    trashDays: instanceTrashDays,
    files: vaultFiles(db, user),
    backupHealth: vaultHealth(db, user),
    ...(space ? { space } : {}),
  }
}

/** Groups items by account, in the order the accounts are listed. */
function byAccount(db: MockDb, items: readonly GeneratedItem[]): [MockAccount, GeneratedItem[]][] {
  const groups = new Map<string, GeneratedItem[]>()
  for (const item of items) {
    const list = groups.get(item.accountId)
    if (list) list.push(item)
    else groups.set(item.accountId, [item])
  }
  return db.accounts.flatMap((account) => {
    const list = groups.get(account.id)
    return list ? [[account, list] as [MockAccount, GeneratedItem[]]] : []
  })
}

export type Audit = (db: MockDb, entry: AuditInput) => void

const auditWords = {
  'assets.trash': [trashAuditMessages.removedOne, trashAuditMessages.removed],
  'assets.restore': [trashAuditMessages.restoredOne, trashAuditMessages.restored],
  'assets.purge': [trashAuditMessages.clearedOne, trashAuditMessages.cleared],
} as const

/** One audit entry per account, as the catalog writes them (`assets.trash`, `.restore`, `.purge`). */
export function auditPerAccount(
  audit: Audit,
  db: MockDb,
  actor: MockUser,
  action: keyof typeof auditWords,
  items: readonly GeneratedItem[],
  detail: Record<string, unknown>,
): void {
  for (const [account, list] of byAccount(db, items)) {
    const [one, many] = auditWords[action]
    audit(db, {
      actor,
      action,
      message: list.length === 1 ? one : many,
      args: { actor: actor.displayName, count: list.length, account: account.name },
      accountId: account.id,
      targetType: 'account',
      targetId: account.id,
      detail: { count: list.length, ...detail, assets: list.slice(0, 100).map((i) => i.id) },
    })
  }
}

/** Puts items in the trash (skipping those already there) and keeps the figures in step. */
export function putInTrash(
  db: MockDb,
  state: LibraryState,
  items: readonly GeneratedItem[],
  entry: TrashEntry,
): GeneratedItem[] {
  const moved: GeneratedItem[] = []
  for (const item of items) {
    if (state.trashed[item.id] || state.purged[item.id]) continue
    state.trashed[item.id] = { ...entry }
    moveFigures(db, item, -1)
    moved.push(item)
  }
  if (moved.length) touch(state)
  return moved
}

/** Deletes items in the trash from the NAS for good (others are skipped). */
function purge(state: LibraryState, items: readonly GeneratedItem[]): GeneratedItem[] {
  const purged: GeneratedItem[] = []
  for (const item of items) {
    if (!state.trashed[item.id]) continue
    // eslint-disable-next-line @typescript-eslint/no-dynamic-delete
    delete state.trashed[item.id]
    state.purged[item.id] = true
    purged.push(item)
  }
  if (purged.length) touch(state)
  return purged
}

/**
 * Mirror mode: the photos held back go to the trash (`POST
 * /accounts/{id}/held/confirm`): the account's photos no longer in iCloud,
 * those that left last first, as many as were held. Returns how many went.
 */
export function trashHeld(db: MockDb, account: MockAccount, count: number): number {
  const state = libraryState(db)
  const spec = specOf(state, account)
  const candidates: GeneratedItem[] = []
  spec.days.forEach((day, i) => {
    if ((spec.left[i] ?? 0) === 0) return
    for (const item of cachedDay(spec, day, state.today)) {
      if (!item.inIcloud && !state.trashed[item.id] && !state.purged[item.id]) {
        candidates.push(item)
      }
    }
  })
  candidates.sort((a, b) => (b.leftIcloudAt ?? 0) - (a.leftIcloudAt ?? 0))
  const moved = putInTrash(db, state, candidates.slice(0, count), {
    at: Date.now(),
    by: null,
    reason: 'mirror',
  })
  if (moved.length) publish('library.changed', { reason: 'removed' }, 'everyone')
  return moved.length
}

/**
 * The end of the trash period: items whose account's trash days have
 * passed are deleted from the NAS, as the server's scheduler does (hourly,
 * and at the end of each sync). The mock does it before every request
 * (`route()` in ../handlers.ts), once the library exists.
 */
export function expireTrash(db: MockDb, now: number, audit: Audit): void {
  const state = db.areas.library as LibraryState | undefined
  if (!state) return
  const days = new Map(db.accounts.map((a) => [a.id, a.detail.policy.trashDays]))
  const due: GeneratedItem[] = []
  for (const [id, entry] of Object.entries(state.trashed)) {
    const accountId = accountOfId(id) ?? ''
    if (entry.at + (days.get(accountId) ?? instanceTrashDays) * dayMs > now) continue
    const item = itemOf(db, state, id)
    if (item) due.push(item)
  }
  if (due.length === 0) return
  const purged = purge(state, due)
  for (const [account, list] of byAccount(db, purged)) {
    audit(db, {
      actor: null,
      action: 'assets.purge',
      message: list.length === 1 ? trashAuditMessages.expiredOne : trashAuditMessages.expired,
      args: { count: list.length, account: account.name, days: account.detail.policy.trashDays },
      accountId: account.id,
      targetType: 'account',
      targetId: account.id,
      detail: {
        count: list.length,
        reason: 'expired',
        assets: list.slice(0, 100).map((i) => i.id),
      },
    })
  }
  publish('library.changed', { reason: 'purged' }, 'everyone')
}

/** The ids of a request body: 1 to 10,000 strings; null otherwise. */
async function readIds(kit: MockKit, request: Request): Promise<string[] | null> {
  const body = await kit.readJson<{ ids: string[] }>(request)
  const ids = Array.isArray(body.ids) ? body.ids.map(String) : []
  return ids.length === 0 || ids.length > 10_000 ? null : ids
}

export function handlers(kit: MockKit): HttpHandler[] {
  const { base, route } = kit

  const removeForbidden = () =>
    kit.problem(403, 'library.remove_forbidden', { message: libraryMessages.removeForbidden })
  const trashForbidden = () =>
    kit.problem(403, 'library.trash_forbidden', { message: trashMessages.trashForbidden })

  /**
   * The items a request names, if the user sees every one and may change
   * every one's account; otherwise the error to answer (nothing changes).
   */
  async function itemsToChange(
    request: Request,
    forbidden: () => Response,
  ): Promise<
    | { db: MockDb; user: MockUser; state: LibraryState; items: GeneratedItem[] }
    | { error: Response }
  > {
    const db = kit.store.get()
    const user = kit.signedIn(db)
    if (!user) return { error: kit.problem(401, 'auth.unauthenticated') }
    const ids = await readIds(kit, request)
    if (!ids) return { error: kit.problem(422, 'validation.failed') }
    const items: GeneratedItem[] = []
    for (const id of ids) {
      const item = findItem(kit, db, user, id)
      if (!item) return { error: kit.problem(404, 'not_found') }
      items.push(item)
    }
    for (const item of items) {
      const account = accountOf(db, item.accountId)
      if (!account || !mayChange(user, account)) return { error: forbidden() }
    }
    return { db, user, state: libraryState(db), items }
  }

  return [
    // Remove from the vault: to the trash, where they wait out the trash period.
    http.post(
      `${base}/library/remove`,
      route(async ({ request }) => {
        const found = await itemsToChange(request, removeForbidden)
        if ('error' in found) return found.error
        const { db, user, state, items } = found
        const moved = putInTrash(db, state, items, { at: Date.now(), by: user.id })
        const result: RemoveResult = {
          removed: moved.length,
          vaultOnly: moved.filter((item) => !item.inIcloud).length,
        }
        if (moved.length) {
          auditPerAccount(kit.audit, db, user, 'assets.trash', moved, { reason: 'removed' })
          kit.publish('library.changed', { reason: 'removed' }, 'everyone')
        }
        return HttpResponse.json(result)
      }),
    ),

    // Restore: back to the library (or the hidden photos) from the trash.
    http.post(
      `${base}/library/restore`,
      route(async ({ request }) => {
        const found = await itemsToChange(request, trashForbidden)
        if ('error' in found) return found.error
        const { db, user, state, items } = found
        const restored: GeneratedItem[] = []
        for (const item of items) {
          if (!state.trashed[item.id]) continue
          // eslint-disable-next-line @typescript-eslint/no-dynamic-delete
          delete state.trashed[item.id]
          moveFigures(db, item, 1)
          restored.push(item)
        }
        if (restored.length) {
          touch(state)
          auditPerAccount(kit.audit, db, user, 'assets.restore', restored, {})
          kit.publish('library.changed', { reason: 'restored' }, 'everyone')
        }
        const result: RestoreResult = { restored: restored.length }
        return HttpResponse.json(result)
      }),
    ),

    // Clear now: delete the chosen items in the trash from the NAS.
    http.post(
      `${base}/library/purge`,
      route(async ({ request }) => {
        const found = await itemsToChange(request, trashForbidden)
        if ('error' in found) return found.error
        const { db, user, state, items } = found
        const purged = purge(state, items)
        if (purged.length) {
          auditPerAccount(kit.audit, db, user, 'assets.purge', purged, { reason: 'now' })
          kit.publish('library.changed', { reason: 'purged' }, 'everyone')
        }
        const result: PurgeResult = { purged: purged.length }
        return HttpResponse.json(result)
      }),
    ),

    // Empty the trash: of every account the user may clear, or of those named.
    http.post(
      `${base}/library/empty-trash`,
      route(async ({ request }) => {
        const db = kit.store.get()
        const user = kit.signedIn(db)
        if (!user) return kit.problem(401, 'auth.unauthenticated')
        const body = await kit.readJson<{ accounts: string[] }>(request)
        let accounts: MockAccount[]
        if (body.accounts === undefined) {
          accounts = db.accounts.filter((a) => kit.canSee(user, a) && mayChange(user, a))
        } else {
          if (!Array.isArray(body.accounts) || body.accounts.length === 0) {
            return kit.problem(422, 'validation.failed')
          }
          accounts = []
          for (const id of body.accounts.map(String)) {
            const account = accountOf(db, id)
            if (!account || !kit.canSee(user, account)) return kit.problem(404, 'not_found')
            accounts.push(account)
          }
          if (accounts.some((a) => !mayChange(user, a))) return trashForbidden()
        }
        const state = libraryState(db)
        const ids = new Set(accounts.map((a) => a.id))
        const items = Object.keys(state.trashed).flatMap((id) => {
          if (!ids.has(accountOfId(id) ?? '')) return []
          const item = itemOf(db, state, id)
          return item ? [item] : []
        })
        const purged = purge(state, items)
        if (purged.length) {
          auditPerAccount(kit.audit, db, user, 'assets.purge', purged, { reason: 'empty' })
          kit.publish('library.changed', { reason: 'purged' }, 'everyone')
        }
        const result: PurgeResult = { purged: purged.length }
        return HttpResponse.json(result)
      }),
    ),
  ]
}

/** Some of an account's recent photos still in iCloud, newest first. */
function recentInIcloud(state: LibraryState, account: MockAccount, count: number): GeneratedItem[] {
  const spec = specOf(state, account)
  const out: GeneratedItem[] = []
  for (const day of spec.days) {
    for (const item of cachedDay(spec, day, state.today)) {
      if (item.inIcloud && !item.hidden && !state.trashed[item.id]) out.push(item)
      if (out.length === count) return out
    }
  }
  return out
}

/** Named changes to a fresh state, for screenshots and tests (`?mock=…&tweak=<name>`). */
export const tweaks: Record<string, (db: MockDb) => void> = {
  /**
   * The trash as the design shows it: five of Ming's photos he removed
   * half an hour ago, and Meiling's nine, all removed thirteen days ago.
   */
  'trash-filled': (db) => {
    const state = libraryState(db)
    const day = dayNumber(new Date()) - 13
    for (const entry of Object.values(state.trashed)) entry.at = localEpoch(day, 20)
    const ming = accountOf(db, 'a_ming')
    if (ming) {
      // Half an hour ago, but today even just after midnight.
      const now = Date.now()
      const at = Math.min(now, Math.max(now - 30 * 60_000, localEpoch(day + 13, 0)))
      putInTrash(db, state, recentInIcloud(state, ming, 5), { at, by: ming.ownerId })
    }
    touch(state)
  },
  /** Nothing in the trash. */
  'trash-empty': (db) => {
    const state = libraryState(db)
    state.trashed = {}
    touch(state)
  },
}
